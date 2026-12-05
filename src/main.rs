mod app;
mod data_file;
mod environment;
mod host;
mod schedule;
mod tui;
mod vault;
mod widget;

use app::{App, PluginEntry, Runner};
use data_file::DataFile;
use environment::{Config, Environment, Mode};
use host::PluginSource;
use std::error::Error;
use tui::Screen;
use vault::Vault;

type Fallible<T> = Result<T, Box<dyn Error>>;

fn main() -> Fallible<()> {
    let environment = Environment::current()?;
    let mode = Mode::parse(&environment.args)?;
    let config_dir = environment.config_dir()?;
    let config = Config::parse(
        DataFile::new(config_dir.join("config.toml")).read_text()?,
    )?;
    let vault = Vault::new(environment.vault_root(&config)?);
    if !vault.root().is_dir() {
        return Err(format!(
            "vault is not a directory: {}",
            vault.root().display()
        )
        .into());
    }

    let mut entries = Vec::new();
    for source in PluginSource::discover(&config_dir.join("plugins"))? {
        let state = vault
            .state_file(&source.name)
            .load_json()?
            .unwrap_or_default();
        entries.push(PluginEntry::load(&source, vault.root(), state));
    }
    let runs = vault.runs_file().load_json()?.unwrap_or_default();
    let mut runner = Runner::new(vault, runs, chrono::Local::now());
    for entry in &mut entries {
        entry.start_if_due(&mut runner)?;
    }

    match mode {
        Mode::Tick => {
            for line in entries.iter().filter_map(PluginEntry::error_line) {
                eprintln!("{line}");
            }
            Ok(())
        }
        Mode::Browse => {
            let screen = Screen::new(ratatui::init(), environment.editor);
            let result = App::new(screen, runner, entries).browse();
            ratatui::restore();
            result
        }
    }
}
