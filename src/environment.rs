use crate::Fallible;
use crate::tui::Theme;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize, serde::Serialize, Default)]
pub struct Config {
    vault: Option<PathBuf>,
    #[serde(default)]
    pub disabled: BTreeSet<String>,
    #[serde(default)]
    pub theme: Theme,
}

impl Config {
    /// The config text with `plugin` added to or removed from
    /// `disabled`, keeping the rest of the file as written.
    pub fn with_plugin_enabled(
        text: &str,
        plugin: &str,
        enabled: bool,
    ) -> Fallible<String> {
        let mut document: toml_edit::DocumentMut = text.parse()?;
        let disabled = document
            .entry("disabled")
            .or_insert_with(|| toml_edit::Array::new().into())
            .as_array_mut()
            .ok_or("config: disabled must be a list of plugin names")?;
        disabled.retain(|name| name.as_str() != Some(plugin));
        if !enabled {
            disabled.push(plugin);
        }
        Ok(document.to_string())
    }
}

pub struct Environment {
    pub args: Vec<String>,
    pub editor: Editor,
    home: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    current_dir: PathBuf,
}

impl Environment {
    pub fn current() -> io::Result<Environment> {
        Ok(Environment {
            args: env::args().skip(1).collect(),
            editor: Editor(env::var("EDITOR").unwrap_or_else(|_| "vi".into())),
            home: env::var_os("HOME").map(PathBuf::from),
            xdg_config_home: env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            xdg_data_home: env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            current_dir: env::current_dir()?,
        })
    }

    pub fn config_dir(&self) -> Fallible<PathBuf> {
        let base = match &self.xdg_config_home {
            Some(dir) => dir.clone(),
            None => self.home()?.join(".config"),
        };
        Ok(base.join("gnosis"))
    }

    /// Plugins' private data, one directory each.
    pub fn data_dir(&self) -> Fallible<PathBuf> {
        let base = match &self.xdg_data_home {
            Some(dir) => dir.clone(),
            None => self.home()?.join(".local/share"),
        };
        Ok(base.join("gnosis"))
    }

    pub fn vault_root(&self, config: &Config) -> Fallible<PathBuf> {
        let root = match &config.vault {
            Some(path) => self.expand_home(path)?,
            None => self.current_dir.clone(),
        };
        match root.is_absolute() {
            true => Ok(root),
            false => Err(format!(
                "vault must be an absolute path: {}",
                root.display()
            )
            .into()),
        }
    }

    fn home(&self) -> Fallible<&Path> {
        Ok(self.home.as_deref().ok_or("HOME is not set")?)
    }

    fn expand_home(&self, path: &Path) -> Fallible<PathBuf> {
        match path.strip_prefix("~") {
            Ok(rest) => Ok(self.home()?.join(rest)),
            Err(_) => Ok(path.to_path_buf()),
        }
    }
}

#[derive(Clone)]
pub struct Editor(String);

impl Editor {
    pub fn command(&self, path: &Path) -> Vec<String> {
        let mut argv: Vec<String> =
            self.0.split_whitespace().map(String::from).collect();
        if argv.is_empty() {
            argv.push("vi".into());
        }
        argv.push(path.to_string_lossy().into_owned());
        argv
    }
}

/// Runs `argv` in `dir` on this process's terminal, returning its
/// exit code, absent when killed by a signal.
pub fn attach(dir: &Path, argv: &[String]) -> io::Result<Option<i32>> {
    let (program, args) = argv.split_first().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "attach needs a program")
    })?;
    Ok(Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()?
        .code())
}
