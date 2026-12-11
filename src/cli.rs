use crate::Fallible;
use crate::environment;
use crate::plugin::{Entrypoint, Options, Prompter};
use crate::session::{Launched, Outcome, PluginState, Session, State, Status};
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
    /// Load a plugin, adding it to the end of the config's `plugins`
    Enable { plugin: String },
    /// Stop loading a plugin, removing it from the config's `plugins`
    Disable { plugin: String },
    /// Edit the gnosis config in $EDITOR
    Config,
    /// Serve the gnosis protocol (PROTOCOL.md) on stdin and stdout
    Rpc,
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

pub struct Console;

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
        options: &mut Options,
    ) -> io::Result<Option<String>> {
        let mut stderr = io::stderr();
        let mut query = String::new();
        loop {
            let shown = options(&query)?;
            writeln!(stderr, "{prompt}")?;
            for (index, option) in shown.iter().enumerate() {
                writeln!(stderr, "{:>3}  {option}", index + 1)?;
            }
            let hint = format!("pick 1-{}, or type to search", shown.len());
            let Some(text) = self.ask(title, &hint)? else {
                return Ok(None);
            };
            let picked = text
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|number| shown.get(number.checked_sub(1)?));
            match picked {
                Some(option) => return Ok(Some(option.clone())),
                None => query = text,
            }
        }
    }

    fn attach(
        &mut self,
        _: &str,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<Option<i32>>> {
        environment::attach(dir, argv).map(Some)
    }
}

impl Console {
    pub fn execute(
        &mut self,
        command: CliCommand,
        session: &mut Session,
    ) -> Fallible<Vec<String>> {
        Ok(match command {
            CliCommand::Plugins => status_lines(&session.state()),
            CliCommand::Activate { plugin, item } => {
                let entrypoint = Entrypoint::Activate { item };
                printed(session.launch(&plugin, entrypoint, self)?)?
            }
            CliCommand::Widget { plugin } => {
                let state = session.state();
                let widget = &state.plugin(&plugin)?.widget;
                vec![serde_json::to_string_pretty(widget)?]
            }
            CliCommand::Settings { plugin } => {
                session.settings(&plugin, self)?;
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
                session.config(self)?;
                Vec::new()
            }
            CliCommand::Plugin(words) => self.command(session, words)?,
            CliCommand::Rpc => unreachable!("main serves rpc"),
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
        let state = session.state();
        let found = state.plugin(&plugin)?;
        if let (Status::Disabled | Status::Broken, error) =
            (found.status, &found.error)
        {
            let reason = error.as_deref().unwrap_or("disabled");
            return Err(format!("{plugin}: {reason}").into());
        }
        let name = match words.next() {
            None => return Ok(usage(found)),
            Some(name) if !found.commands.contains(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(found));
                return Err(lines.join("\n").into());
            }
            Some(name) => name,
        };
        let entrypoint = Entrypoint::Command {
            name,
            args: words.collect(),
        };
        printed(session.launch(&plugin, entrypoint, self)?)
    }
}

fn printed(launched: Launched) -> Fallible<Vec<String>> {
    match launched.outcome {
        Outcome::Failed(error) => Err(error.into()),
        Outcome::Ok | Outcome::Cancelled => Ok(launched.output),
    }
}

fn status_lines(state: &State) -> Vec<String> {
    let width = state
        .plugins
        .iter()
        .map(|plugin| plugin.name.len())
        .max()
        .unwrap_or(0);
    state
        .plugins
        .iter()
        .map(|plugin| {
            let error = plugin.error.as_deref().unwrap_or_default();
            let status = match plugin.status {
                Status::Ready => String::new(),
                Status::Disabled => "disabled".into(),
                Status::Broken => format!("broken: {error}"),
                Status::Failed => format!("failed: {error}"),
            };
            format!("{:width$}  {status}", plugin.name)
                .trim_end()
                .into()
        })
        .collect()
}

fn usage(plugin: &PluginState) -> Vec<String> {
    let name = &plugin.name;
    if plugin.commands.is_empty() {
        return vec![format!("{name} has no commands")];
    }
    let mut lines = vec![format!("usage: gnosis {name} <command>")];
    lines.extend(
        plugin
            .commands
            .iter()
            .map(|command| format!("  {command}")),
    );
    lines
}
