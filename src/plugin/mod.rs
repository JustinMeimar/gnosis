mod ctx;
mod lua;
mod manifest;

use crate::Fallible;
use crate::environment::Editor;
use crate::vault;
pub use ctx::Cancelled;
use ctx::PluginFiles;
pub use lua::Plugin;
pub use manifest::KeyBinding;
use manifest::Manifest;
use serde::{Deserialize, Serialize};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

/// Keys gnosis keeps for itself; plugins bind any other character.
pub const RESERVED_KEYS: &str = "hjklcsq?123456789";

/// A plugin's file stem: how the config, clients and the shell
/// address it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PluginName(String);

impl Deref for PluginName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The choices matching a query, as `ctx.choose` lists them.
pub type Options<'a> = dyn FnMut(&str) -> io::Result<Vec<String>> + 'a;

pub type JsonTable = serde_json::Map<String, serde_json::Value>;

/// The client a plugin call talks to: the TUI when browsing, the
/// terminal when run from the shell, a remote client over `gnosis rpc`.
/// `None` means the user cancelled.
pub trait Prompter {
    fn ask(
        &mut self,
        title: &str,
        question: &str,
    ) -> io::Result<Option<String>>;
    /// `options` gives the choices matching what the user has typed.
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &mut Options,
    ) -> io::Result<Option<String>>;
    /// Runs `argv` in `dir` with the user attached, returning its exit
    /// code, itself absent when killed by a signal.
    fn attach(
        &mut self,
        title: &str,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<Option<i32>>>;
}

/// Which module function a call runs: `start`, `activate` (given the
/// chosen widget span's value, if any), or one of `commands`.
#[derive(Deserialize)]
#[serde(tag = "call", rename_all = "lowercase")]
pub enum Entrypoint {
    Start,
    Activate {
        item: Option<String>,
    },
    Command {
        name: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

pub struct PluginSource {
    pub name: PluginName,
    pub path: PathBuf,
}

impl PluginSource {
    pub fn manifest_path(&self) -> PathBuf {
        self.path.with_extension("toml")
    }

    pub fn load(
        &self,
        vault_root: &Path,
        data_root: &Path,
        editor: &Editor,
    ) -> Fallible<Plugin> {
        let path = self.manifest_path();
        let manifest: Manifest = match vault::read_text(&path)? {
            Some(text) => toml::from_str(&text)
                .map_err(|error| format!("{}: {error}", path.display()))?,
            None => Manifest::default(),
        };
        let code = fs::read_to_string(&self.path)?;
        let files = PluginFiles {
            vault: vault_root.to_path_buf(),
            data: data_root.join(&*self.name),
            editor: editor.clone(),
        };
        Ok(Plugin::load(&self.name, &code, manifest, files)?)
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
                let name = PluginName(
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                );
                sources.push(PluginSource { name, path });
            }
        }
        sources.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(sources)
    }
}
