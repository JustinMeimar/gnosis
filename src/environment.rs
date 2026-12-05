use crate::Fallible;
use serde::Deserialize;
use std::env;
use std::io;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: gnosis [tick | [--] <plugin> [command] [args]]";

/// How gnosis was invoked. `Browse` opens the TUI. `Tick` runs
/// whatever plugins are due and exits, printing load errors to
/// stderr; meant for cron or a shell hook. `Command` runs one
/// plugin command from the shell; `--` forces a plugin name that
/// would otherwise be read as a builtin.
pub enum Mode {
    Browse,
    Tick,
    Command(Invocation),
}

pub struct Invocation {
    pub plugin: String,
    pub command: Option<String>,
    pub args: Vec<String>,
}

impl Mode {
    pub fn parse(args: &[String]) -> Fallible<Mode> {
        match args {
            [] => Ok(Mode::Browse),
            [verb] if verb == "tick" => Ok(Mode::Tick),
            [separator, words @ ..] if separator == "--" => {
                Self::command(words)
            }
            words => Self::command(words),
        }
    }

    fn command(words: &[String]) -> Fallible<Mode> {
        match words {
            [plugin, rest @ ..] => Ok(Mode::Command(Invocation {
                plugin: plugin.clone(),
                command: rest.first().cloned(),
                args: rest.iter().skip(1).cloned().collect(),
            })),
            [] => Err(USAGE.into()),
        }
    }
}

#[derive(Deserialize, Default)]
pub struct Config {
    vault: Option<PathBuf>,
}

impl Config {
    pub const TEMPLATE: &str = "# vault = \"~/notes\"\n";

    pub fn parse(text: Option<String>) -> Fallible<Config> {
        match text {
            Some(text) => Ok(toml::from_str(&text)?),
            None => Ok(Config::default()),
        }
    }
}

pub struct Environment {
    pub args: Vec<String>,
    pub editor: String,
    home: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    current_dir: PathBuf,
}

impl Environment {
    pub fn current() -> io::Result<Environment> {
        Ok(Environment {
            args: env::args().skip(1).collect(),
            editor: env::var("EDITOR").unwrap_or_else(|_| "vi".into()),
            home: env::var_os("HOME").map(PathBuf::from),
            xdg_config_home: env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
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
