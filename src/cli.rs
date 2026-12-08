use crate::Fallible;
use crate::environment::Editor;
use crate::plugin::{CommandDeclaration, Entrypoint};
use crate::session::{Conversation, Session};
use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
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
    /// Complete due plugin runs that need no input
    Tick,
    /// List plugins and whether they are due, broken or disabled
    Plugins,
    /// Run a plugin's scheduled `run` now
    Run { plugin: String },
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

impl Conversation for Console {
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

    fn edit(&mut self, path: &Path) -> io::Result<()> {
        self.0.open(path)
    }
}

impl Console {
    pub fn execute(
        &mut self,
        command: CliCommand,
        session: &mut Session,
    ) -> Fallible<Vec<String>> {
        Ok(match command {
            CliCommand::Tick => {
                session.start_due(self)?;
                for line in session.error_lines() {
                    eprintln!("{line}");
                }
                Vec::new()
            }
            CliCommand::Plugins => session.status_lines(),
            CliCommand::Run { plugin } => {
                session.launch(session.find(&plugin)?, Entrypoint::Run, self)?
            }
            CliCommand::Activate { plugin, item } => {
                let entrypoint = Entrypoint::Activate { item };
                session.launch(session.find(&plugin)?, entrypoint, self)?
            }
            CliCommand::Widget { plugin } => {
                let index = session.find(&plugin)?;
                let widget = session.widget(index);
                vec![serde_json::to_string_pretty(&widget)?]
            }
            CliCommand::Settings { plugin } => {
                let index = session.find(&plugin)?;
                session.edit_settings(index, self)?;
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
            None => return Ok(usage(&plugin, commands)),
            Some(name) if !commands.contains_key(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(&plugin, commands));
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

fn usage(
    plugin: &str,
    commands: &BTreeMap<String, CommandDeclaration>,
) -> Vec<String> {
    if commands.is_empty() {
        return vec![format!("{plugin} has no commands")];
    }
    let width = commands.keys().map(String::len).max().unwrap_or(0);
    let mut lines = vec![format!("usage: gnosis {plugin} <command>")];
    lines.extend(commands.iter().map(|(name, declaration)| {
        let key = declaration.key.map(|key| format!(" (key {key})"));
        let help = &declaration.help;
        format!("  {name:width$}  {help}{}", key.unwrap_or_default())
    }));
    lines
}
