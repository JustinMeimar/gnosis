mod cli;
mod environment;
mod plugin;
mod rpc;
mod session;
mod tui;
mod vault;
mod widget;

use cli::{CliCommand, Console};
use environment::Environment;
use session::Session;
use std::error::Error;
use std::process::ExitCode;
use std::time::Instant;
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
        let mut screen = Screen::new(ratatui::init(), Instant::now());
        let result = browse(&environment, &mut screen);
        ratatui::restore();
        return result;
    };
    if let CliCommand::Rpc = command {
        return rpc::serve(&environment);
    }
    let mut session = Session::load(&environment)?;
    let output = Console.execute(command, &mut session)?;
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
