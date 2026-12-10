use super::ctx::{Ctx, JSON_TO_LUA, LUA_TO_JSON, PluginFiles};
use super::manifest::{KeyBinding, Manifest, Permission};
use super::{Entrypoint, Prompter};
use crate::widget::Widget;
use mlua::{
    ChunkMode, FromLua, FromLuaMulti, Function, HookTriggers, IntoLuaMulti,
    Lua, LuaOptions, LuaSerdeExt, MultiValue, StdLib, Table, Value, Variadic,
    VmState,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const MEMORY_LIMIT: usize = 64 << 20;
const INSTRUCTIONS_PER_TICK: u32 = 10_000;
const TICKS_PER_CALL: u32 = 10_000;

/// A plugin's sandboxed module and what its manifest grants it.
pub struct Plugin {
    name: String,
    lua: Lua,
    module: Table,
    budget: InstructionBudget,
    files: PluginFiles,
    permissions: BTreeSet<Permission>,
    pub keys: BTreeMap<char, KeyBinding>,
}

impl Plugin {
    pub fn load(
        name: &str,
        code: &str,
        manifest: Manifest,
        files: PluginFiles,
    ) -> mlua::Result<Plugin> {
        let lua = sandboxed_lua()?;
        let budget = InstructionBudget::install(&lua)?;
        let settings = lua.to_value_with(&manifest.settings, JSON_TO_LUA)?;
        let module: Table = lua
            .load(code)
            .set_name(format!("={name}"))
            .set_mode(ChunkMode::Text)
            .call(settings)?;
        manifest
            .check_keys(&command_names(&module)?)
            .map_err(|error| {
                mlua::Error::runtime(format!("{name}.toml: {error}"))
            })?;
        Ok(Plugin {
            name: name.to_string(),
            lua,
            module,
            budget,
            files,
            permissions: manifest.permissions,
            keys: manifest.keys,
        })
    }

    pub fn commands(&self) -> mlua::Result<Vec<String>> {
        command_names(&self.module)
    }

    pub fn call(
        &self,
        entrypoint: &Entrypoint,
        prompter: &mut dyn Prompter,
    ) -> mlua::Result<Vec<String>> {
        let (function, args): (Option<Function>, Vec<String>) = match entrypoint
        {
            Entrypoint::Start => (self.module.get("start")?, Vec::new()),
            Entrypoint::Activate { item } => {
                (self.module.get("activate")?, item.iter().cloned().collect())
            }
            Entrypoint::Command { name, args } => {
                let commands: Option<Table> = self.module.get("commands")?;
                let command = match commands {
                    Some(commands) => commands.get(name.as_str())?,
                    None => None,
                };
                let command = command.ok_or_else(|| {
                    mlua::Error::runtime(format!("no command named {name}"))
                })?;
                (Some(command), args.clone())
            }
        };
        let Some(function) = function else {
            return Ok(Vec::new());
        };
        let values: MultiValue =
            self.invoke(function, Variadic::from_iter(args), Some(prompter))?;
        self.output_lines(values)
    }

    pub fn widget(&self) -> mlua::Result<Option<Widget>> {
        let Some(view) = self.module.get::<Option<Function>>("widget")? else {
            return Ok(None);
        };
        let value: Value = self.invoke(view, (), None)?;
        self.lua.from_value_with(value, LUA_TO_JSON).map(Some)
    }

    fn invoke<R: FromLuaMulti>(
        &self,
        function: Function,
        args: impl IntoLuaMulti,
        prompter: Option<&mut dyn Prompter>,
    ) -> mlua::Result<R> {
        self.budget.refill();
        let ctx = Ctx {
            name: &self.name,
            files: &self.files,
            permissions: &self.permissions,
            prompter: prompter.map(RefCell::new),
        };
        self.lua
            .scope(|scope| function.call((ctx.table(&self.lua, scope)?, args)))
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
}

fn command_names(module: &Table) -> mlua::Result<Vec<String>> {
    let Some(commands) = module.get::<Option<Table>>("commands")? else {
        return Ok(Vec::new());
    };
    let mut names = commands
        .pairs::<String, Function>()
        .map(|pair| pair.map(|(name, _)| name))
        .collect::<mlua::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn sandboxed_lua() -> mlua::Result<Lua> {
    let libs = StdLib::TABLE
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
