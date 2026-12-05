use crate::data_file::DataFile;
use crate::schedule::Cadence;
use crate::vault::{FileAccess, VaultPath};
use crate::widget::Widget;
use mlua::{
    ChunkMode, DeserializeOptions, FromLua, FromLuaMulti, Function,
    HookTriggers, IntoLuaMulti, Lua, LuaOptions, LuaSerdeExt, MultiValue,
    SerializeOptions, StdLib, Table, Thread, ThreadStatus, Value, Variadic,
    VmState,
};
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub type JsonTable = serde_json::Map<String, serde_json::Value>;
type PendingFiles = BTreeMap<VaultPath, String>;

const MEMORY_LIMIT: usize = 64 << 20;
const INSTRUCTIONS_PER_TICK: u32 = 10_000;
const TICKS_PER_CALL: u32 = 10_000;
const LUA_TO_JSON: DeserializeOptions =
    DeserializeOptions::new().encode_empty_tables_as_array(true);
const JSON_TO_LUA: SerializeOptions = SerializeOptions::new()
    .serialize_none_to_null(false)
    .serialize_unit_to_null(false);
/// Keys gnosis keeps for itself; plugins bind any other character.
pub const RESERVED_KEYS: &str = "hjklcq";

/// A plugin's code and the user's settings overrides, read from
/// `<name>.lua` and `<name>.toml` side by side.
pub struct PluginSource {
    pub name: String,
    pub path: PathBuf,
    pub code: String,
    pub settings: Option<String>,
}

impl PluginSource {
    pub fn read(path: &Path) -> io::Result<PluginSource> {
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(PluginSource {
            name,
            path: path.to_path_buf(),
            code: fs::read_to_string(path)?,
            settings: DataFile::new(Self::settings_path(path)).read_text()?,
        })
    }

    pub fn settings_path(code_path: &Path) -> PathBuf {
        code_path.with_extension("toml")
    }

    pub fn discover(dir: &Path) -> io::Result<Vec<PluginSource>> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let mut sources = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "lua") {
                sources.push(PluginSource::read(&path)?);
            }
        }
        sources.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(sources)
    }
}

/// [Gnosis Doc] `Plugin`
/// -------------------------------------------------------------
/// A loaded Lua plugin in its own sandboxed interpreter. The
/// module may declare `every`, `creates`, `run`, `widget`,
/// `activate` (enter on its widget, given the row under the cursor)
/// and `commands`, each with a `help` line and optionally a `key`
/// that runs it on the focused widget's row, and calls the global `settings { ... }` with its
/// defaults to receive them merged with the user's overrides.
/// Plugins never touch disk directly: reads go through
/// FileAccess, and created files stay pending until gnosis
/// writes them.
pub struct Plugin {
    lua: Lua,
    module: Table,
    api: Table,
    budget: InstructionBudget,
    capabilities: Rc<PluginCapabilities>,
    cadence: Option<Cadence>,
    settings: JsonTable,
    commands: BTreeMap<String, CommandDeclaration>,
}

/// What `g.plugins.list()` shows of each discovered plugin, as
/// `{ name, state = "ready" | "waiting" | "broken" | "disabled" }`
/// with `error` when broken.
#[derive(Serialize, Clone)]
pub struct PluginStatus {
    pub name: String,
    #[serde(flatten)]
    pub state: PluginState,
}

#[derive(Serialize, Clone)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum PluginState {
    Ready,
    Waiting,
    Broken { error: String },
    Disabled,
}

/// A change to the plugin set a run asks for through `g.plugins`,
/// carried out by gnosis once the run completes.
pub enum PluginRequest {
    Enable { plugin: String, enabled: bool },
    Configure { plugin: String },
}

pub struct CommandDeclaration {
    pub help: String,
    pub key: Option<char>,
}

/// One execution of a plugin entrypoint as a coroutine. It
/// pauses at each `g.ask`, `g.choose` or `g.open`, and can be
/// aborted back to the state it started with.
pub struct PluginRun {
    thread: Thread,
    started: bool,
    args: Vec<String>,
    state_before: JsonTable,
}

/// Where a run stopped: waiting on the user, or finished with
/// output lines.
pub enum RunStep {
    Ask(String),
    Choose {
        prompt: String,
        options: Vec<String>,
    },
    Open(PathBuf),
    Done(Vec<String>),
}

/// Which module function a run starts from: `run`, `activate`
/// (given the chosen list row's value, if any), or one of
/// `commands`.
pub enum Entrypoint {
    Run,
    Activate { item: Option<String> },
    Command { name: String, args: Vec<String> },
}

impl Plugin {
    pub fn load(
        source: &PluginSource,
        vault_root: &Path,
        state: JsonTable,
    ) -> mlua::Result<Plugin> {
        let lua = Self::sandboxed_lua()?;
        let budget = InstructionBudget::install(&lua)?;
        let overrides = match &source.settings {
            Some(text) => toml::from_str(text).map_err(|error| {
                mlua::Error::runtime(format!("{}.toml: {error}", source.name))
            })?,
            None => JsonTable::new(),
        };
        let settings = Self::install_settings(&lua, overrides)?;
        let module: Table = lua
            .load(&source.code)
            .set_name(format!("={}", source.name))
            .set_mode(ChunkMode::Text)
            .eval()?;
        let cadence = match module.get::<Option<String>>("every")? {
            Some(text) => Some(Cadence::parse(&text).ok_or_else(|| {
                mlua::Error::runtime(format!("bad every: {text}"))
            })?),
            None => None,
        };
        let commands = Self::declared_commands(&module)?;
        let creatable_dir = match module.get::<Option<String>>("creates")? {
            Some(dir) => {
                Some(VaultPath::parse(&dir).map_err(mlua::Error::external)?)
            }
            None => None,
        };
        let capabilities = Rc::new(PluginCapabilities {
            files: FileAccess::new(vault_root.to_path_buf(), creatable_dir),
            state: RefCell::new(state),
            pending_files: RefCell::default(),
            roster: RefCell::default(),
            plugin_requests: RefCell::default(),
        });
        let api = capabilities.api_table(&lua)?;
        Ok(Plugin {
            lua,
            module,
            api,
            budget,
            capabilities,
            cadence,
            settings: settings.take(),
            commands,
        })
    }

    pub fn settings(&self) -> &JsonTable {
        &self.settings
    }

    pub fn commands(&self) -> &BTreeMap<String, CommandDeclaration> {
        &self.commands
    }

    pub fn cadence(&self) -> Option<Cadence> {
        self.cadence
    }

    pub fn state(&self) -> JsonTable {
        self.capabilities.state.borrow().clone()
    }

    pub fn take_pending_files(&self) -> PendingFiles {
        self.capabilities.pending_files.take()
    }

    pub fn take_plugin_requests(&self) -> Vec<PluginRequest> {
        self.capabilities.plugin_requests.take()
    }

    pub fn start(
        &self,
        entrypoint: &Entrypoint,
        roster: &[PluginStatus],
    ) -> mlua::Result<Option<PluginRun>> {
        self.capabilities.roster.replace(roster.to_vec());
        let (function, args) = match entrypoint {
            Entrypoint::Run => (self.module.get("run")?, Vec::new()),
            Entrypoint::Activate { item } => {
                (self.module.get("activate")?, item.iter().cloned().collect())
            }
            Entrypoint::Command { name, args } => {
                let command = self
                    .module
                    .get::<Option<Table>>("commands")?
                    .map(|commands| {
                        commands.get::<Option<Table>>(name.as_str())
                    })
                    .transpose()?
                    .flatten();
                let function = command
                    .map(|command| command.get::<Option<Function>>("run"))
                    .transpose()?
                    .flatten();
                (function, args.clone())
            }
        };
        let Some(function): Option<Function> = function else {
            return Ok(None);
        };
        Ok(Some(PluginRun {
            thread: self.lua.create_thread(function)?,
            started: false,
            args,
            state_before: self.state(),
        }))
    }

    pub fn resume(
        &self,
        run: &mut PluginRun,
        answer: Option<String>,
    ) -> mlua::Result<RunStep> {
        self.budget.refill();
        let yielded = match run.started {
            true => run.thread.resume::<MultiValue>(answer),
            false => {
                run.started = true;
                let args = Variadic::from_iter(mem::take(&mut run.args));
                run.thread
                    .resume::<MultiValue>((self.api.clone(), args))
            }
        };
        let step = yielded.and_then(|values| match run.thread.status() {
            ThreadStatus::Resumable => self.requested_step(values),
            _ => self.output_lines(values).map(RunStep::Done),
        });
        if step.is_err() {
            self.abort(run);
        }
        step
    }

    pub fn abort(&self, run: &PluginRun) {
        *self.capabilities.state.borrow_mut() = run.state_before.clone();
        self.capabilities.pending_files.borrow_mut().clear();
        self.capabilities.plugin_requests.borrow_mut().clear();
    }

    pub fn widget(
        &self,
        roster: &[PluginStatus],
    ) -> mlua::Result<Option<Widget>> {
        self.capabilities.roster.replace(roster.to_vec());
        let Some(view) = self.module.get::<Option<Function>>("widget")? else {
            return Ok(None);
        };
        self.budget.refill();
        let value: Value = view.call(self.api.clone())?;
        self.lua.from_value_with(value, LUA_TO_JSON).map(Some)
    }

    fn output_lines(&self, values: MultiValue) -> mlua::Result<Vec<String>> {
        match values.into_iter().next() {
            None | Some(Value::Nil) => Ok(Vec::new()),
            Some(Value::Table(lines)) => lines.sequence_values().collect(),
            Some(value) => Ok(String::from_lua(value, &self.lua)?
                .lines()
                .map(String::from)
                .collect()),
        }
    }

    fn declared_commands(
        module: &Table,
    ) -> mlua::Result<BTreeMap<String, CommandDeclaration>> {
        let Some(commands) = module.get::<Option<Table>>("commands")? else {
            return Ok(BTreeMap::new());
        };
        let mut declared = BTreeMap::new();
        let mut bound = BTreeMap::new();
        for pair in commands.pairs::<String, Table>() {
            let (name, command) = pair?;
            let key = match command.get::<Option<String>>("key")? {
                Some(text) => Some(command_key(&name, &text)?),
                None => None,
            };
            if let Some(key) = key
                && let Some(other) = bound.insert(key, name.clone())
            {
                return Err(mlua::Error::runtime(format!(
                    "commands {other} and {name} both bind {key}"
                )));
            }
            let help = command.get::<Option<String>>("help")?;
            let help = help.unwrap_or_default();
            declared.insert(name, CommandDeclaration { help, key });
        }
        Ok(declared)
    }

    fn install_settings(
        lua: &Lua,
        overrides: JsonTable,
    ) -> mlua::Result<Rc<RefCell<JsonTable>>> {
        let resolved = Rc::new(RefCell::new(JsonTable::new()));
        let captured = resolved.clone();
        let declare = lua.create_function(move |lua, defaults: Value| {
            let mut merged: JsonTable =
                lua.from_value_with(defaults, LUA_TO_JSON)?;
            for (key, value) in &overrides {
                let slot = merged.get_mut(key).ok_or_else(|| {
                    mlua::Error::runtime(format!("unknown setting: {key}"))
                })?;
                *slot = value.clone();
            }
            let table = lua.to_value_with(&merged, JSON_TO_LUA);
            *captured.borrow_mut() = merged;
            table
        })?;
        lua.globals().set("settings", declare)?;
        Ok(resolved)
    }

    fn requested_step(&self, values: MultiValue) -> mlua::Result<RunStep> {
        let (kind, text, options) =
            <(String, String, Option<Vec<String>>)>::from_lua_multi(
                values, &self.lua,
            )?;
        match (kind.as_str(), options) {
            ("ask", _) => Ok(RunStep::Ask(text)),
            ("choose", Some(options)) if !options.is_empty() => {
                Ok(RunStep::Choose {
                    prompt: text,
                    options,
                })
            }
            ("choose", _) => {
                Err(mlua::Error::runtime("choose needs a list of options"))
            }
            ("open", _) => self
                .capabilities
                .openable(&text)
                .map(RunStep::Open)
                .map_err(mlua::Error::external),
            _ => Err(mlua::Error::runtime(format!("unknown request: {kind}"))),
        }
    }

    fn sandboxed_lua() -> mlua::Result<Lua> {
        let libs = StdLib::COROUTINE
            | StdLib::TABLE
            | StdLib::STRING
            | StdLib::UTF8
            | StdLib::MATH
            | StdLib::OS;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.set_memory_limit(MEMORY_LIMIT)?;
        let globals = lua.globals();
        for name in ["dofile", "loadfile", "load", "print"] {
            globals.raw_set(name, Value::Nil)?;
        }
        let os: Table = globals.get("os")?;
        let clock_only_os = lua.create_table()?;
        for name in ["time", "date", "clock", "difftime"] {
            clock_only_os.set(name, os.get::<Value>(name)?)?;
        }
        globals.set("os", clock_only_os)?;
        Ok(lua)
    }
}

struct InstructionBudget {
    ticks_left: Rc<Cell<u32>>,
}

impl InstructionBudget {
    fn install(lua: &Lua) -> mlua::Result<InstructionBudget> {
        let ticks_left = Rc::new(Cell::new(TICKS_PER_CALL));
        let hook_ticks = ticks_left.clone();
        let triggers =
            HookTriggers::new().every_nth_instruction(INSTRUCTIONS_PER_TICK);
        lua.set_global_hook(triggers, move |_, _| {
            hook_ticks.set(hook_ticks.get().saturating_sub(1));
            match hook_ticks.get() {
                0 => Err(mlua::Error::runtime("instruction budget exhausted")),
                _ => Ok(VmState::Continue),
            }
        })?;
        Ok(InstructionBudget { ticks_left })
    }

    fn refill(&self) {
        self.ticks_left.set(TICKS_PER_CALL);
    }
}

/// The `g` table handed to plugins: `g.files`, `g.state`, `g.ask`,
/// `g.choose` and `g.open`. Owns the plugin's state and files it created but
/// gnosis has not yet written.
struct PluginCapabilities {
    files: FileAccess,
    state: RefCell<JsonTable>,
    pending_files: RefCell<PendingFiles>,
    roster: RefCell<Vec<PluginStatus>>,
    plugin_requests: RefCell<Vec<PluginRequest>>,
}

impl PluginCapabilities {
    fn api_table(self: &Rc<Self>, lua: &Lua) -> mlua::Result<Table> {
        let files = lua.create_table()?;
        files.set("list", self.bind(lua, Self::list_files)?)?;
        files.set("read", self.bind(lua, Self::read_file)?)?;
        files.set("stat", self.bind(lua, Self::stat_file)?)?;
        files.set("create", self.bind(lua, Self::create_file)?)?;

        let state = lua.create_table()?;
        state.set("get", self.bind(lua, Self::get_state)?)?;
        state.set("set", self.bind(lua, Self::set_state)?)?;

        let plugins = lua.create_table()?;
        plugins.set("list", self.bind(lua, Self::list_plugins)?)?;
        plugins.set("enable", self.bind(lua, Self::enable_plugin)?)?;
        plugins.set("configure", self.bind(lua, Self::configure_plugin)?)?;

        let coroutine: Table = lua.globals().get("coroutine")?;
        let yield_request: Function = coroutine.get("yield")?;
        let api = lua.create_table()?;
        api.set("files", files)?;
        api.set("state", state)?;
        api.set("plugins", plugins)?;
        for request in ["ask", "choose", "open"] {
            api.set(request, yield_request.bind(request)?)?;
        }
        Ok(api)
    }

    fn bind<A: FromLuaMulti + 'static, R: IntoLuaMulti + 'static>(
        self: &Rc<Self>,
        lua: &Lua,
        method: fn(&Self, &Lua, A) -> mlua::Result<R>,
    ) -> mlua::Result<Function> {
        let capabilities = self.clone();
        lua.create_function(move |lua, args| method(&capabilities, lua, args))
    }

    fn list_files(&self, _: &Lua, _: ()) -> mlua::Result<Vec<String>> {
        let mut found: BTreeSet<VaultPath> = self
            .files
            .list()
            .map_err(mlua::Error::external)?
            .into_iter()
            .collect();
        found.extend(self.pending_files.borrow().keys().cloned());
        Ok(found.iter().map(VaultPath::to_string).collect())
    }

    fn read_file(&self, _: &Lua, path: String) -> mlua::Result<String> {
        let path = VaultPath::parse(&path).map_err(mlua::Error::external)?;
        match self.pending_files.borrow().get(&path) {
            Some(text) => Ok(text.clone()),
            None => self.files.read(&path).map_err(mlua::Error::external),
        }
    }

    fn stat_file(&self, lua: &Lua, path: String) -> mlua::Result<Value> {
        let path = VaultPath::parse(&path).map_err(mlua::Error::external)?;
        let stat = self.files.stat(&path).map_err(mlua::Error::external)?;
        lua.to_value(&stat)
    }

    fn create_file(
        &self,
        _: &Lua,
        (path, text): (String, String),
    ) -> mlua::Result<bool> {
        let path = VaultPath::parse(&path).map_err(mlua::Error::external)?;
        let creatable = self
            .files
            .is_creatable(&path)
            .map_err(mlua::Error::external)?;
        let mut pending = self.pending_files.borrow_mut();
        if !creatable || pending.contains_key(&path) {
            return Ok(false);
        }
        pending.insert(path, text);
        Ok(true)
    }

    fn list_plugins(&self, lua: &Lua, _: ()) -> mlua::Result<Value> {
        lua.to_value_with(&*self.roster.borrow(), JSON_TO_LUA)
    }

    fn enable_plugin(
        &self,
        _: &Lua,
        (plugin, enabled): (String, bool),
    ) -> mlua::Result<()> {
        self.request_for(PluginRequest::Enable { plugin, enabled })
    }

    fn configure_plugin(&self, _: &Lua, plugin: String) -> mlua::Result<()> {
        self.request_for(PluginRequest::Configure { plugin })
    }

    fn request_for(&self, request: PluginRequest) -> mlua::Result<()> {
        let (PluginRequest::Enable { plugin, .. }
        | PluginRequest::Configure { plugin }) = &request;
        if !self
            .roster
            .borrow()
            .iter()
            .any(|status| &status.name == plugin)
        {
            return Err(mlua::Error::runtime(format!(
                "no plugin named {plugin}"
            )));
        }
        self.plugin_requests.borrow_mut().push(request);
        Ok(())
    }

    fn get_state(&self, lua: &Lua, key: String) -> mlua::Result<Value> {
        match self.state.borrow().get(&key) {
            Some(value) => lua.to_value_with(value, JSON_TO_LUA),
            None => Ok(Value::Nil),
        }
    }

    fn set_state(
        &self,
        lua: &Lua,
        (key, value): (String, Value),
    ) -> mlua::Result<()> {
        match value {
            Value::Nil => self.state.borrow_mut().remove(&key),
            value => self
                .state
                .borrow_mut()
                .insert(key, lua.from_value_with(value, LUA_TO_JSON)?),
        };
        Ok(())
    }

    fn openable(&self, path: &str) -> io::Result<PathBuf> {
        let path = VaultPath::parse(path)?;
        match self.pending_files.borrow().contains_key(&path) {
            true => Ok(path.under(self.files.root())),
            false => self.files.existing(&path),
        }
    }
}

fn command_key(name: &str, text: &str) -> mlua::Result<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(key), None)
            if (key.is_alphanumeric() || key.is_ascii_punctuation())
                && !RESERVED_KEYS.contains(key) =>
        {
            Ok(key)
        }
        _ => Err(mlua::Error::runtime(format!(
            "command {name}: key {text:?} must be one character, not one of {RESERVED_KEYS}"
        ))),
    }
}
