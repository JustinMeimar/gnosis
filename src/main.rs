mod cli;
mod console;
mod data_file;
mod editor;
mod environment;
mod host;
mod schedule;
mod session;
mod tui;
mod vault;
mod widget;

use chrono::Local;
use cli::CliCommand;
use console::Console;
use data_file::DataFile;
use editor::Editor;
use environment::{Config, Environment};
use host::{Entrypoint, PluginSource};
use session::{PluginCommand, PluginEntry, Runner, Session};
use std::error::Error;
use std::process::ExitCode;
use tui::{BrowseExit, Browser, Screen};
use vault::Vault;

type Fallible<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gnosis: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Fallible<()> {
    let environment = Environment::current()?;
    /// NOTE(refactor): This seems like the Environment struct
    /// could simply hold a field for Editor, and never have 
    /// it as an intemediate String type. 
    let editor = Editor::new(environment.editor.clone());
    let Some(command) = CliCommand::parse(&environment.args) else {
        let mut screen = Screen::new(ratatui::init(), editor);
        let result = browse(&environment, &mut screen);
        ratatui::restore();
        return result;
    };
    let mut session = gather(&environment)?;
    let mut console = Console::new(editor);
    let output = match command {
        CliCommand::Tick => {
            session.start_due(&mut console)?;
            for line in session.error_lines() {
                eprintln!("{line}");
            }
            Vec::new()
        }
        CliCommand::Plugins => session.status_lines(),
        CliCommand::Run { plugin } => {
            session.invoke(&plugin, Entrypoint::Run, &mut console)?
        }
        CliCommand::Activate { plugin, item } => {
            let entrypoint = Entrypoint::Activate { item };
            session.invoke(&plugin, entrypoint, &mut console)?
        }
        CliCommand::Widget { plugin } => {
            let index = session.find(&plugin)?;
            let widget = session.widget(index);
            vec![serde_json::to_string_pretty(&widget)?]
        }
        CliCommand::Settings { plugin } => {
            let index = session.find(&plugin)?;
            session.edit_settings(index, &mut console)?;
            session.error_lines()
        }
        CliCommand::Enable { plugin } => {
            session.set_enabled(&plugin, true)?;
            session.error_lines()
        }
        CliCommand::Disable { plugin } => {
            session.set_enabled(&plugin, false)?;
            Vec::new()
        }
        CliCommand::Config => {
            session.edit_config(&mut console)?;
            Vec::new()
        }
        CliCommand::Plugin(words) => {
            let command = PluginCommand::from_words(words)
                .ok_or("usage: gnosis -- <plugin> [command] [args]")?;
            session.command(command, &mut console)?
        }
    };
    for line in output {
        println!("{line}");
    }
    Ok(())
}

fn browse(environment: &Environment, screen: &mut Screen) -> Fallible<()> {
    loop {
        let session = gather(environment)?;
        match Browser::new(screen, session).browse()? {
            BrowseExit::Quit => return Ok(()),
            BrowseExit::Restart => {}
        }
    }
}

fn gather(environment: &Environment) -> Fallible<Session> {
    let config_dir = environment.config_dir()?;
    let config_file = config_dir.join("config.toml");
    let config =
        Config::parse(DataFile::new(config_file.clone()).read_text()?)?;
    let vault = Vault::new(environment.vault_root(&config)?);
    if !vault.root().is_dir() {
        return Err(format!(
            "vault is not a directory: {}",
            vault.root().display()
        )
        .into());
    }
    let runs = vault.runs_file().load_json()?.unwrap_or_default();
    let runner = Runner::new(vault, runs, Local::now());
    let mut entries = Vec::new();
    for source in PluginSource::discover(&config_dir.join("plugins"))? {
        entries.push(match config.disabled.contains(&source.name) {
            true => PluginEntry::disabled(&source),
            false => runner.load(&source)?,
        });
    }
    Ok(Session::new(config_file, runner, entries))
}
