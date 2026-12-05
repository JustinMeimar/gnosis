use crate::session::PluginCommand;
use clap::{Parser, Subcommand};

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

impl PluginCommand {
    pub fn from_words(words: Vec<String>) -> Option<PluginCommand> {
        let mut words = words.into_iter();
        Some(PluginCommand {
            plugin: words.next()?,
            command: words.next(),
            args: words.collect(),
        })
    }
}
