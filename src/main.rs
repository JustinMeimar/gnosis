mod app;
mod console;
mod dashboard;
mod data_file;
mod editor;
mod environment;
mod host;
mod schedule;
mod tui;
mod vault;
mod widget;

use app::{App, Exit, Runner, Session};
use console::Console;
use data_file::DataFile;
use editor::Editor;
use environment::{Config, Environment, Mode};
use host::PluginSource;
use std::error::Error;
use std::process::ExitCode;
use tui::Screen;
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
    let mode = Mode::parse(&environment.args)?;
    let editor = Editor::new(environment.editor.clone());
    match mode {
        Mode::Tick => {
            for line in gather(&environment)?.error_lines() {
                eprintln!("{line}");
            }
            Ok(())
        }
        Mode::Command(invocation) => {
            let mut console = Console::new(editor);
            let output =
                gather(&environment)?.command(invocation, &mut console)?;
            for line in output {
                println!("{line}");
            }
            Ok(())
        }
        Mode::Browse => {
            let mut screen = Screen::new(ratatui::init(), editor);
            let result = browse(&environment, &mut screen);
            ratatui::restore();
            result
        }
    }
}

fn browse(environment: &Environment, screen: &mut Screen) -> Fallible<()> {
    loop {
        let session = gather(environment)?;
        match App::new(screen, session).browse()? {
            Exit::Quit => return Ok(()),
            Exit::Restart => {}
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
    let mut runner = Runner::new(vault, runs, chrono::Local::now());
    let mut entries = Vec::new();
    for source in PluginSource::discover(&config_dir.join("plugins"))? {
        entries.push(runner.load(&source)?);
    }
    Ok(Session {
        config_file,
        runner,
        entries,
    })
}
