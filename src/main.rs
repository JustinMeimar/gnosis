mod cli;
mod environment;
mod plugin;
mod session;
mod tui;
mod vault;
mod widget;

use cli::{CliCommand, Console};
use environment::Environment;
use session::Session;
use std::error::Error;
use std::process::ExitCode;
use tui::{BrowseExit, Screen};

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
    let Some(command) = CliCommand::parse(&environment.args) else {
        let mut screen =
            Screen::new(ratatui::init(), environment.editor.clone());
        let result = browse(&environment, &mut screen);
        ratatui::restore();
        return result;
    };
    let mut session = Session::load(&environment)?;
    let output = Console(environment.editor).execute(command, &mut session)?;
    for line in output {
        println!("{line}");
    }
    Ok(())
}

fn browse(environment: &Environment, screen: &mut Screen) -> Fallible<()> {
    loop {
        let session = Session::load(environment)?;
        match tui::browse(screen, session)? {
            BrowseExit::Quit => return Ok(()),
            BrowseExit::Restart => {}
        }
    }
}
