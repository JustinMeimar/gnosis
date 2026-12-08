mod lua;
mod manifest;
mod schedule;

use crate::Fallible;
pub use lua::{Plugin, SuspendedRun};
use manifest::Manifest;
pub use schedule::RunLog;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Keys gnosis keeps for itself; plugins bind any other character.
pub const RESERVED_KEYS: &str = "hjklcq";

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
        state: JsonTable,
    ) -> Fallible<Plugin> {
        let path = self.manifest_path();
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let manifest: Manifest = toml::from_str(&text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let code = fs::read_to_string(&self.path)?;
        Ok(Plugin::load(
            &self.name, &code, manifest, vault_root, state,
        )?)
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

/// Where a run stopped: waiting on the user, or finished with
/// output lines.
pub enum RunStep {
    Done(Vec<String>),
    Waiting(SuspendedRun),
}

pub enum Interaction {
    Ask(String),
    Choose {
        prompt: String,
        options: Vec<String>,
    },
    Open(PathBuf),
}

/// Which module function a run starts from: `run`, `activate`
/// (given the chosen list row's value, if any), or one of
/// `commands`.
pub enum Entrypoint {
    Run,
    Activate { item: Option<String> },
    Command { name: String, args: Vec<String> },
}

pub type JsonTable = serde_json::Map<String, serde_json::Value>;
