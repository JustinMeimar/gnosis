use super::manifest::{Capabilities, Manifest};
use super::schedule::Cadence;
use super::{
    CommandDeclaration, Entrypoint, Interaction, JsonTable, PluginRequest,
    PluginStatus, RESERVED_KEYS, RunStep,
};
use crate::vault::{FileAccess, VaultPath};
use crate::widget::Widget;
use mlua::{
    ChunkMode, DeserializeOptions, FromLua, FromLuaMulti, Function,
    HookTriggers, IntoLuaMulti, Lua, LuaOptions, LuaSerdeExt, MultiValue,
    SerializeOptions, StdLib, Table, Thread, ThreadStatus, Value, Variadic,
    VmState,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

type PendingFiles = BTreeMap<VaultPath, String>;

const MEMORY_LIMIT: usize = 64 << 20;
const INSTRUCTIONS_PER_TICK: u32 = 10_000;
const TICKS_PER_CALL: u32 = 10_000;
const LUA_TO_JSON: DeserializeOptions =
    DeserializeOptions::new().encode_empty_tables_as_array(true);
const JSON_TO_LUA: SerializeOptions = SerializeOptions::new()
    .serialize_none_to_null(false)
    .serialize_unit_to_null(false);

/// A plugin's module, sandbox and host-provided `g` table.
pub struct Plugin {
    lua: Lua,
    module: Table,
    api: Table,
    budget: InstructionBudget,
    context: Rc<PluginContext>,
    allowed_interactions: BTreeSet<String>,
    pub cadence: Option<Cadence>,
    pub commands: BTreeMap<String, CommandDeclaration>,
}

/// One execution of a plugin entrypoint as a coroutine. It
/// pauses at each `g.ask`, `g.choose` or `g.open`, and can be
/// aborted back to the state it started with.
pub struct SuspendedRun {
    pub interaction: Interaction,
    thread: Thread,
    state_before: JsonTable,
}

impl Plugin {
    pub fn load(
        name: &str,
        code: &str,
        manifest: Manifest,
        vault_root: &Path,
        state: JsonTable,
    ) -> mlua::Result<Plugin> {
        let lua = Self::sandboxed_lua()?;
        let budget = InstructionBudget::install(&lua)?;
        let context = Rc::new(PluginContext {
            files: FileAccess::new(
                vault_root.to_path_buf(),
                manifest.capabilities.creates.clone(),
            ),
            state: RefCell::new(state),
            pending_files: RefCell::default(),
            roster: RefCell::default(),
            plugin_requests: RefCell::default(),
        });
        let api = context
            .api_table(&lua, &manifest.capabilities)
            .map_err(|error| {
                mlua::Error::runtime(format!("{name}.toml: {error}"))
            })?;
        let settings = lua.to_value_with(&manifest.settings, JSON_TO_LUA)?;
        let module: Table = lua
            .load(code)
            .set_name(format!("={name}"))
            .set_mode(ChunkMode::Text)
            .call(settings)?;
        let commands = Self::declared_commands(&module)?;
        Ok(Plugin {
            lua,
            module,
            api,
            budget,
            context,
            cadence: manifest.run_cadence,
            allowed_interactions: manifest.capabilities.interactions,
            commands,
        })
    }

    pub fn state(&self) -> JsonTable {
        self.context.state.borrow().clone()
    }

    pub fn take_pending_files(&self) -> PendingFiles {
        self.context.pending_files.take()
    }

    pub fn take_plugin_requests(&self) -> Vec<PluginRequest> {
        self.context.plugin_requests.take()
    }

    pub fn start(
        &self,
        entrypoint: &Entrypoint,
        roster: &[PluginStatus],
    ) -> mlua::Result<RunStep> {
        self.context.roster.replace(roster.to_vec());
        let (function, args) = match entrypoint {
            Entrypoint::Run => (self.module.get("run")?, Vec::new()),
            Entrypoint::Activate { item } => {
                (self.module.get("activate")?, item.iter().cloned().collect())
            }
            Entrypoint::Command { name, args } => {
                let commands: Option<Table> = self.module.get("commands")?;
                let command: Option<Table> = match commands {
                    Some(commands) => commands.get(name.as_str())?,
                    None => None,
                };
                let function = match command {
                    Some(command) => command.get("run")?,
                    None => None,
                };
                (function, args.clone())
            }
        };
        let Some(function): Option<Function> = function else {
            return Ok(RunStep::Done(Vec::new()));
        };
        let thread = self.lua.create_thread(function)?;
        self.advance(
            thread,
            self.state(),
            (self.api.clone(), Variadic::from_iter(args)),
        )
    }

    pub fn resume(
        &self,
        run: SuspendedRun,
        answer: Option<String>,
    ) -> mlua::Result<RunStep> {
        self.advance(run.thread, run.state_before, answer)
    }

    fn advance(
        &self,
        thread: Thread,
        state_before: JsonTable,
        args: impl IntoLuaMulti,
    ) -> mlua::Result<RunStep> {
        self.budget.refill();
        let rollback = |_: &mlua::Error| self.restore(state_before.clone());
        let values = thread
            .resume::<MultiValue>(args)
            .inspect_err(rollback)?;
        if thread.status() == ThreadStatus::Resumable {
            let interaction = self.interaction(values).inspect_err(rollback)?;
            Ok(RunStep::Waiting(SuspendedRun {
                thread,
                state_before,
                interaction,
            }))
        } else {
            self.output_lines(values)
                .map(RunStep::Done)
                .inspect_err(rollback)
        }
    }

    pub fn abort(&self, run: SuspendedRun) {
        self.restore(run.state_before);
    }

    fn restore(&self, state: JsonTable) {
        self.context.state.replace(state);
        self.context.pending_files.borrow_mut().clear();
        self.context.plugin_requests.borrow_mut().clear();
    }

    pub fn widget(
        &self,
        roster: &[PluginStatus],
    ) -> mlua::Result<Option<Widget>> {
        self.context.roster.replace(roster.to_vec());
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
            let help = command
                .get::<Option<String>>("help")?
                .unwrap_or_default();
            declared.insert(name, CommandDeclaration { help, key });
        }
        Ok(declared)
    }

    fn interaction(&self, values: MultiValue) -> mlua::Result<Interaction> {
        let (request_name, text, options) =
            <(String, String, Option<Vec<String>>)>::from_lua_multi(
                values, &self.lua,
            )?;
        if !self.allowed_interactions.contains(&request_name) {
            return Err(mlua::Error::runtime(format!(
                "interaction not granted: {request_name}"
            )));
        }
        match request_name.as_str() {
            "ask" => Ok(Interaction::Ask(text)),
            "choose" => {
                let options = options
                    .filter(|list| !list.is_empty())
                    .ok_or_else(|| {
                        mlua::Error::runtime("choose needs a list of options")
                    })?;
                Ok(Interaction::Choose {
                    prompt: text,
                    options,
                })
            }
            "open" => self
                .context
                .openable(VaultPath::try_from(text)?)
                .map(Interaction::Open)
                .map_err(mlua::Error::external),
            _ => Err(mlua::Error::runtime(format!(
                "unknown interaction: {request_name}"
            ))),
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
struct PluginContext {
    files: FileAccess,
    state: RefCell<JsonTable>,
    pending_files: RefCell<PendingFiles>,
    roster: RefCell<Vec<PluginStatus>>,
    plugin_requests: RefCell<Vec<PluginRequest>>,
}

impl PluginContext {
    fn api_table(
        self: &Rc<Self>,
        lua: &Lua,
        grants: &Capabilities,
    ) -> mlua::Result<Table> {
        let coroutine: Table = lua.globals().get("coroutine")?;
        let suspend: Function = coroutine.get("yield")?;
        let api = lua.create_table()?;
        let files = lua.create_table()?;
        let plugins = lua.create_table()?;
        for name in &grants.files {
            let function = match name.as_str() {
                "list" => self.bind(lua, Self::list_files),
                "read" => self.bind(lua, Self::read_file),
                "stat" => self.bind(lua, Self::stat_file),
                _ => return Err(unknown_capability(name)),
            }?;
            files.set(name.as_str(), function)?;
        }
        if grants.creates.is_some() {
            files.set("create", self.bind(lua, Self::create_file)?)?;
        }
        for name in &grants.plugins {
            let function = match name.as_str() {
                "list" => self.bind(lua, Self::list_plugins),
                "enable" => self.bind(lua, Self::enable_plugin),
                "configure" => self.bind(lua, Self::configure_plugin),
                _ => return Err(unknown_capability(name)),
            }?;
            plugins.set(name.as_str(), function)?;
        }
        for name in &grants.interactions {
            if !matches!(name.as_str(), "ask" | "choose" | "open") {
                return Err(unknown_capability(name));
            }
            api.set(name.as_str(), suspend.bind(name.as_str())?)?;
        }
        api.set("files", files)?;
        api.set("plugins", plugins)?;
        if grants.state {
            api.set(
                "state",
                lua.create_table_from([
                    ("get", self.bind(lua, Self::get_state)?),
                    ("set", self.bind(lua, Self::set_state)?),
                ])?,
            )?;
        }
        Ok(api)
    }

    fn bind<A: FromLuaMulti + 'static, R: IntoLuaMulti + 'static>(
        self: &Rc<Self>,
        lua: &Lua,
        method: fn(&Self, &Lua, A) -> mlua::Result<R>,
    ) -> mlua::Result<Function> {
        let context = self.clone();
        lua.create_function(move |lua, args| method(&context, lua, args))
    }

    fn list_files(&self, _: &Lua, _: ()) -> mlua::Result<Vec<String>> {
        let mut found = self.files.list()?;
        found.extend(self.pending_files.borrow().keys().cloned());
        Ok(found.iter().map(VaultPath::to_string).collect())
    }

    fn read_file(&self, _: &Lua, path: VaultPath) -> mlua::Result<String> {
        match self.pending_files.borrow().get(&path) {
            Some(text) => Ok(text.clone()),
            None => Ok(self.files.read(&path)?),
        }
    }

    fn stat_file(&self, lua: &Lua, path: VaultPath) -> mlua::Result<Value> {
        let stat = self.files.stat(&path)?;
        lua.to_value(&stat)
    }

    fn create_file(
        &self,
        _: &Lua,
        (path, text): (VaultPath, String),
    ) -> mlua::Result<bool> {
        let creatable = self.files.is_creatable(&path)?;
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

    fn openable(&self, path: VaultPath) -> std::io::Result<PathBuf> {
        match self.pending_files.borrow().contains_key(&path) {
            true => Ok(path.under(self.files.root())),
            false => self.files.existing(&path),
        }
    }
}

fn unknown_capability(name: &str) -> mlua::Error {
    mlua::Error::runtime(format!("unknown capability: {name}"))
}

impl FromLua for VaultPath {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok(Self::try_from(String::from_lua(value, lua)?)?)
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
