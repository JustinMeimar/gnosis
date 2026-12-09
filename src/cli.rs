use crate::Fallible;
use crate::environment::{self, Editor};
use crate::plugin::{Entrypoint, Prompter};
use crate::session::Session;
use clap::{Parser, Subcommand};
use std::io::{self, Write as _};
use std::path::Path;

/// A plugin host for a notes vault. With no command, opens the
/// TUI. Any other word names a plugin: `gnosis <plugin> [command]
/// [args]`; `gnosis -- <plugin> ...` reaches a plugin whose name
/// matches a builtin.
#[derive(Parser)]
#[command(name = "gnosis")]
struct Cli {
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Subcommand)]
pub enum CliCommand {
    /// List plugins and whether they are broken or disabled
    Plugins,
    /// Do what enter does on a plugin's widget, optionally on the
    /// list row with this value
    Activate {
        plugin: String,
        item: Option<String>,
    },
    /// Print a plugin's widget as JSON
    Widget { plugin: String },
    /// Edit a plugin's settings in $EDITOR
    Settings { plugin: String },
    /// Load a plugin again, removing it from the config's `disabled`
    Enable { plugin: String },
    /// Stop loading a plugin, adding it to the config's `disabled`
    Disable { plugin: String },
    /// Edit the gnosis config in $EDITOR
    Config,
    #[command(external_subcommand)]
    Plugin(Vec<String>),
}

impl CliCommand {
    /// None means browse in the TUI. Exits with usage on bad input.
    pub fn parse(args: &[String]) -> Option<CliCommand> {
        match args {
            [separator, words @ ..] if separator == "--" => {
                Some(CliCommand::Plugin(words.to_vec()))
            }
            _ => {
                Cli::parse_from(
                    std::iter::once("gnosis")
                        .chain(args.iter().map(String::as_str)),
                )
                .command
            }
        }
    }
}

pub struct Console(pub Editor);

impl Prompter for Console {
    fn ask(&mut self, _: &str, question: &str) -> io::Result<Option<String>> {
        let mut stderr = io::stderr();
        write!(stderr, "{question}\n> ")?;
        stderr.flush()?;
        let mut line = String::new();
        match io::stdin().read_line(&mut line)? {
            0 => Ok(None),
            _ => Ok(Some(line.trim_end_matches(['\n', '\r']).into())),
        }
    }

    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<Option<String>> {
        let mut stderr = io::stderr();
        writeln!(stderr, "{prompt}")?;
        for (index, option) in options.iter().enumerate() {
            writeln!(stderr, "{:>3}  {option}", index + 1)?;
        }
        let range = format!("pick 1-{}", options.len());
        loop {
            let Some(text) = self.ask(title, &range)? else {
                return Ok(None);
            };
            let picked = text
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|number| options.get(number.checked_sub(1)?));
            if let Some(option) = picked {
                return Ok(Some(option.clone()));
            }
        }
    }

    fn attach(
        &mut self,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<i32>> {
        environment::attach(dir, argv)
    }

    fn editor(&self) -> &Editor {
        &self.0
    }
}

impl Console {
    pub fn execute(
        &mut self,
        command: CliCommand,
        session: &mut Session,
    ) -> Fallible<Vec<String>> {
        Ok(match command {
            CliCommand::Plugins => session.status_lines(),
            CliCommand::Activate { plugin, item } => {
                let entrypoint = Entrypoint::Activate { item };
                session.launch(session.find(&plugin)?, entrypoint, self)?
            }
            CliCommand::Widget { plugin } => {
                let index = session.find(&plugin)?;
                vec![serde_json::to_string_pretty(&session.widget(index))?]
            }
            CliCommand::Settings { plugin } => {
                session.edit_settings(session.find(&plugin)?, self)?;
                Vec::new()
            }
            CliCommand::Enable { plugin } => {
                session.set_enabled(&plugin, true)?;
                Vec::new()
            }
            CliCommand::Disable { plugin } => {
                session.set_enabled(&plugin, false)?;
                Vec::new()
            }
            CliCommand::Config => {
                session.edit_config(self)?;
                Vec::new()
            }
            CliCommand::Plugin(words) => self.command(session, words)?,
        })
    }

    fn command(
        &mut self,
        session: &mut Session,
        words: Vec<String>,
    ) -> Fallible<Vec<String>> {
        let mut words = words.into_iter();
        let plugin = words
            .next()
            .ok_or("usage: gnosis -- <plugin> [command] [args]")?;
        let index = session.find(&plugin)?;
        let commands = session.commands(index)?;
        let name = match words.next() {
            None => return Ok(usage(&plugin, &commands)),
            Some(name) if !commands.contains(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(&plugin, &commands));
                return Err(lines.join("\n").into());
            }
            Some(name) => name,
        };
        let entrypoint = Entrypoint::Command {
            name,
            args: words.collect(),
        };
        session.launch(index, entrypoint, self)
    }
}

fn usage(plugin: &str, commands: &[String]) -> Vec<String> {
    if commands.is_empty() {
        return vec![format!("{plugin} has no commands")];
    }
    let mut lines = vec![format!("usage: gnosis {plugin} <command>")];
    lines.extend(commands.iter().map(|name| format!("  {name}")));
    lines
}
