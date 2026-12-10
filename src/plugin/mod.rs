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
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Keys gnosis keeps for itself; plugins bind any other character.
pub const RESERVED_KEYS: &str = "hjklcsq?";

pub type JsonTable = serde_json::Map<String, serde_json::Value>;

/// Where a plugin call prompts and runs interactive programs: the TUI when
/// browsing, the terminal when run from the shell. `None` means the
/// user cancelled.
pub trait Prompter {
    fn ask(
        &mut self,
        title: &str,
        question: &str,
    ) -> io::Result<Option<String>>;
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<Option<String>>;
    fn attach(
        &mut self,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<i32>>;
    fn editor(&self) -> &Editor;

    fn edit(&mut self, path: &Path) -> io::Result<()> {
        let argv = self.editor().command(path);
        self.attach(Path::new("."), &argv).map(drop)
    }
}

/// Which module function a call runs: `start`, `activate` (given the
/// chosen widget span's value, if any), or one of `commands`.
pub enum Entrypoint {
    Start,
    Activate { item: Option<String> },
    Command { name: String, args: Vec<String> },
}

pub struct PluginSource {
    pub name: String,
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
            data: data_root.join(&self.name),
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
                let name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                sources.push(PluginSource { name, path });
            }
        }
        sources.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(sources)
    }
}
