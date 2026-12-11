use super::Prompter;
use super::manifest::Permission;
use crate::environment::Editor;
use crate::vault::{self, VaultPath};
use mlua::{
    DeserializeOptions, FromLua, Function, Lua, LuaSerdeExt, MultiValue, Scope,
    SerializeOptions, Table, Value,
};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const LUA_TO_JSON: DeserializeOptions =
    DeserializeOptions::new().encode_empty_tables_as_array(true);
pub const JSON_TO_LUA: SerializeOptions = SerializeOptions::new()
    .serialize_none_to_null(false)
    .serialize_unit_to_null(false);

/// Where a plugin's files live, and the editor `ctx.open` runs on them.
pub struct PluginFiles {
    pub vault: PathBuf,
    pub data: PathBuf,
    pub editor: Editor,
}

impl PluginFiles {
    fn data_file(&self, key: &VaultPath) -> PathBuf {
        self.data.join(format!("{key}.json"))
    }

    fn load(&self, key: &VaultPath) -> io::Result<Option<serde_json::Value>> {
        match vault::read_text(&self.data_file(key))? {
            Some(text) => Ok(Some(serde_json::from_str(&text)?)),
            None => Ok(None),
        }
    }

    fn save(
        &self,
        key: &VaultPath,
        value: Option<serde_json::Value>,
    ) -> io::Result<()> {
        let file = self.data_file(key);
        match value {
            Some(value) => vault::write_text(&file, &value.to_string()),
            None => vault::remove(&file),
        }
    }
}

/// What `ctx.run` reports: the exit code, absent when killed by a
/// signal, and the captured output.
#[derive(serde::Serialize)]
struct RunOutput {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, argv: &[String]) -> mlua::Result<RunOutput> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| mlua::Error::runtime("run needs a program"))?;
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()?;
    Ok(RunOutput {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// The user dismissed a prompt; the plugin call that asked unwinds.
#[derive(Debug)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("cancelled")
    }
}

impl Error for Cancelled {}

/// The `ctx` table one plugin call receives. Every method is
/// present; those the manifest does not grant raise when called.
/// Without a prompter, as when drawing widgets, prompts raise too.
pub struct Ctx<'a, 'p> {
    pub name: &'a str,
    pub files: &'a PluginFiles,
    pub permissions: &'a BTreeSet<Permission>,
    pub prompter: Option<RefCell<&'p mut dyn Prompter>>,
}

impl<'env> Ctx<'env, '_> {
    pub fn table<'scope>(
        &'env self,
        lua: &Lua,
        scope: &'scope Scope<'scope, 'env>,
    ) -> mlua::Result<Table> {
        use Permission::*;
        let vault = &self.files.vault;
        let methods = [
            (
                "list",
                Some(ReadVault),
                scope.create_function(|_, ()| Ok(vault::list(vault)?))?,
            ),
            (
                "read",
                Some(ReadVault),
                scope.create_function(|_, path: VaultPath| {
                    Ok(vault::read(vault, &path)?)
                })?,
            ),
            (
                "stat",
                Some(ReadVault),
                scope.create_function(|lua, path: VaultPath| {
                    lua.to_value_with(&vault::stat(vault, &path)?, JSON_TO_LUA)
                })?,
            ),
            (
                "write",
                Some(WriteVault),
                scope.create_function(
                    |_, (path, text): (VaultPath, String)| {
                        Ok(vault::write_text(
                            &vault::resolve(vault, &path)?,
                            &text,
                        )?)
                    },
                )?,
            ),
            (
                "remove",
                Some(WriteVault),
                scope.create_function(|_, path: VaultPath| {
                    Ok(vault::remove(&vault::resolve(vault, &path)?)?)
                })?,
            ),
            (
                "load",
                Some(ReadData),
                scope.create_function(|lua, key: VaultPath| {
                    lua.to_value_with(&self.files.load(&key)?, JSON_TO_LUA)
                })?,
            ),
            (
                "save",
                Some(WriteData),
                scope.create_function(
                    |lua, (key, value): (VaultPath, Value)| {
                        let value = match value {
                            Value::Nil => None,
                            value => {
                                Some(lua.from_value_with(value, LUA_TO_JSON)?)
                            }
                        };
                        Ok(self.files.save(&key, value)?)
                    },
                )?,
            ),
            (
                "run",
                Some(Run),
                scope.create_function(|lua, argv: Vec<String>| {
                    lua.to_value_with(&run(vault, &argv)?, JSON_TO_LUA)
                })?,
            ),
            (
                "attach",
                Some(Run),
                scope.create_function(|_, argv: Vec<String>| {
                    self.prompt(|prompter| {
                        prompter.attach(self.name, vault, &argv)
                    })
                })?,
            ),
            (
                "ask",
                None,
                scope.create_function(|_, question: String| {
                    self.prompt(|prompter| prompter.ask(self.name, &question))
                })?,
            ),
            (
                "choose",
                None,
                scope.create_function(
                    |_, (prompt, options): (String, Choices)| {
                        let mut matching =
                            |query: &str| options.matching(query);
                        self.prompt(|prompter| {
                            prompter.choose(self.name, &prompt, &mut matching)
                        })
                    },
                )?,
            ),
            (
                "open",
                None,
                scope.create_function(|_, path: Option<VaultPath>| {
                    let target = match path {
                        Some(path) => vault::resolve(vault, &path)?,
                        None => vault.clone(),
                    };
                    let argv = self.files.editor.command(&target);
                    self.prompt(|prompter| {
                        prompter.attach(self.name, vault, &argv)
                    })
                    .map(drop)
                })?,
            ),
        ];
        let ctx = lua.create_table()?;
        for (method, permission, function) in methods {
            match permission.filter(|p| !self.permissions.contains(p)) {
                None => ctx.set(method, function)?,
                Some(missing) => {
                    ctx.set(method, denied(lua, method, missing)?)?
                }
            }
        }
        Ok(ctx)
    }

    fn prompt<R>(
        &self,
        interact: impl FnOnce(&mut dyn Prompter) -> io::Result<Option<R>>,
    ) -> mlua::Result<R> {
        let prompter = self
            .prompter
            .as_ref()
            .ok_or_else(|| mlua::Error::runtime("widgets cannot prompt"))?;
        interact(*prompter.borrow_mut())?
            .ok_or_else(|| mlua::Error::external(Cancelled))
    }
}

fn denied(
    lua: &Lua,
    method: &'static str,
    missing: Permission,
) -> mlua::Result<Function> {
    lua.create_function(move |_, _: MultiValue| -> mlua::Result<()> {
        Err(mlua::Error::runtime(format!(
            "ctx.{method} needs permission {missing}"
        )))
    })
}

/// What `ctx.choose` picks from: a list filtered by what the user
/// types, or a function from the typed query to its choices.
enum Choices {
    Listed(Vec<String>),
    Searched(Function),
}

impl Choices {
    fn matching(&self, query: &str) -> io::Result<Vec<String>> {
        match self {
            Choices::Listed(options) => {
                let query = query.to_lowercase();
                Ok(options
                    .iter()
                    .filter(|option| option.to_lowercase().contains(&query))
                    .cloned()
                    .collect())
            }
            Choices::Searched(search) => search
                .call(query)
                .map_err(|error| io::Error::other(error.to_string())),
        }
    }
}

impl FromLua for Choices {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        match value {
            Value::Function(search) => Ok(Choices::Searched(search)),
            value => match Vec::<String>::from_lua(value, lua)? {
                options if options.is_empty() => Err(mlua::Error::runtime(
                    "choose needs a list of options or a function",
                )),
                options => Ok(Choices::Listed(options)),
            },
        }
    }
}

impl FromLua for VaultPath {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok(Self::try_from(String::from_lua(value, lua)?)?)
    }
}
