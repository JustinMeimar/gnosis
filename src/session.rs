use crate::Fallible;
use crate::data_file::DataFile;
use crate::environment::Config;
use crate::host::{
    Entrypoint, JsonTable, Plugin, PluginRun, PluginSource, RunStep,
};
use crate::schedule::RunLog;
use crate::vault::Vault;
use crate::widget::Widget;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub enum UserReply {
    Answer(String),
    Abort,
}

/// Where a suspended run asks its questions and opens its files:
/// the TUI when browsing, the terminal when run from the shell.
pub trait Conversation {
    fn ask(&mut self, title: &str, question: &str) -> io::Result<UserReply>;
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<UserReply>;
    fn edit(&mut self, path: &Path) -> io::Result<()>;
}

/// A command typed as `gnosis <plugin> [command] [args]`.
pub struct PluginCommand {
    pub plugin: String,
    pub command: Option<String>,
    pub args: Vec<String>,
}

pub enum RunOutcome {
    Completed(Vec<String>),
    Aborted,
}

/// Drives plugin runs and commits their results: writes created
/// files, saves plugin state, and records completed scheduled runs
/// in the RunLog. Holds a single `now` so one invocation sees one
/// time.
pub struct Runner {
    vault: Vault,
    runs: RunLog,
    now: DateTime<Local>,
}

impl Runner {
    pub fn new(vault: Vault, runs: RunLog, now: DateTime<Local>) -> Runner {
        Runner { vault, runs, now }
    }

    pub fn load(&self, source: &PluginSource) -> Fallible<PluginEntry> {
        let state = self
            .vault
            .state_file(&source.name)
            .load_json()?
            .unwrap_or_default();
        Ok(PluginEntry::load(source, self.vault.root(), state))
    }

    fn is_due(&self, name: &str, plugin: &Plugin) -> bool {
        plugin
            .cadence()
            .is_some_and(|cadence| self.runs.is_due(name, cadence, self.now))
    }

    fn start(
        &self,
        plugin: &Plugin,
        entrypoint: &Entrypoint,
    ) -> Fallible<Option<SuspendedRun>> {
        let Some(mut run) = plugin.start(entrypoint)? else {
            return Ok(None);
        };
        let step = self.advance(plugin, &mut run, None)?;
        Ok(Some(SuspendedRun { run, step }))
    }

    fn advance(
        &self,
        plugin: &Plugin,
        run: &mut PluginRun,
        answer: Option<String>,
    ) -> Fallible<RunStep> {
        let step = plugin.resume(run, answer)?;
        if let RunStep::Open(_) = step {
            self.vault
                .create_new_files(plugin.take_pending_files())?;
        }
        Ok(step)
    }

    fn finish(
        &mut self,
        name: &str,
        plugin: &Plugin,
        entrypoint: &Entrypoint,
    ) -> Fallible<()> {
        self.vault
            .create_new_files(plugin.take_pending_files())?;
        self.vault
            .state_file(name)
            .save_json(&plugin.state())?;
        if let Entrypoint::Run = entrypoint {
            self.runs.record(name, self.now);
            self.vault.runs_file().save_json(&self.runs)?;
        }
        Ok(())
    }
}

struct SuspendedRun {
    run: PluginRun,
    step: RunStep,
}

impl SuspendedRun {
    fn converse(
        self,
        title: &str,
        plugin: &Plugin,
        runner: &Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        let SuspendedRun { mut run, mut step } = self;
        loop {
            let reply = match step {
                RunStep::Done(output) => {
                    return Ok(RunOutcome::Completed(output));
                }
                RunStep::Ask(question) => conversation.ask(title, &question)?,
                RunStep::Choose { prompt, options } => {
                    conversation.choose(title, &prompt, &options)?
                }
                RunStep::Open(path) => {
                    conversation.edit(&path)?;
                    step = runner.advance(plugin, &mut run, None)?;
                    continue;
                }
            };
            let answer = match reply {
                UserReply::Answer(text) => text,
                UserReply::Abort => {
                    plugin.abort(&run);
                    return Ok(RunOutcome::Aborted);
                }
            };
            step = runner.advance(plugin, &mut run, Some(answer))?;
        }
    }
}

/// One discovered plugin: loaded or broken, plus a scheduled run
/// that is due and waiting on the user, and its latest widget.
pub struct PluginEntry {
    name: String,
    source: PathBuf,
    plugin: Option<Plugin>,
    waiting: Option<SuspendedRun>,
    error: Option<String>,
    widget: Option<Widget>,
}

impl PluginEntry {
    fn load(
        source: &PluginSource,
        vault_root: &Path,
        state: JsonTable,
    ) -> PluginEntry {
        let (plugin, error) = match Plugin::load(source, vault_root, state) {
            Ok(plugin) => (Some(plugin), None),
            Err(error) => (None, Some(error.to_string())),
        };
        PluginEntry {
            name: source.name.clone(),
            source: source.path.clone(),
            plugin,
            waiting: None,
            error,
            widget: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn is_broken(&self) -> bool {
        self.error.is_some()
    }

    /// The widget to show: the last error if the plugin is broken.
    pub fn panel(&self) -> Option<Widget> {
        match &self.error {
            Some(error) => Some(Widget::error(&self.name, error)),
            None => self.widget.clone(),
        }
    }

    fn error_line(&self) -> Option<String> {
        self.error
            .as_ref()
            .map(|error| format!("{}: {error}", self.name))
    }

    fn loaded(&self) -> Fallible<&Plugin> {
        match &self.plugin {
            Some(plugin) => Ok(plugin),
            None => Err(self.error_line().unwrap_or_default().into()),
        }
    }

    fn start_if_due(&mut self, runner: &mut Runner) -> Fallible<()> {
        let Some(plugin) = &self.plugin else {
            return Ok(());
        };
        if !runner.is_due(&self.name, plugin) {
            return Ok(());
        }
        match runner.start(plugin, &Entrypoint::Run) {
            Ok(
                None
                | Some(SuspendedRun {
                    step: RunStep::Done(_),
                    ..
                }),
            ) => runner.finish(&self.name, plugin, &Entrypoint::Run)?,
            Ok(Some(suspended)) => self.waiting = Some(suspended),
            Err(error) => self.error = Some(error.to_string()),
        }
        Ok(())
    }

    /// Runs an entrypoint to completion, resuming a waiting
    /// scheduled run for `Run`. A failure is kept as the entry's
    /// error so the dashboard shows it, and also returned.
    fn launch(
        &mut self,
        entrypoint: Entrypoint,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        let outcome = self.try_launch(&entrypoint, runner, conversation);
        self.error = outcome.as_ref().err().map(ToString::to_string);
        outcome
    }

    fn try_launch(
        &mut self,
        entrypoint: &Entrypoint,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        let waiting = match entrypoint {
            Entrypoint::Run => self.waiting.take(),
            _ => None,
        };
        let plugin = self.loaded()?;
        let suspended = match waiting {
            Some(suspended) => Some(suspended),
            None => runner.start(plugin, entrypoint)?,
        };
        let outcome = match suspended {
            Some(suspended) => {
                suspended.converse(&self.name, plugin, runner, conversation)?
            }
            None => RunOutcome::Completed(Vec::new()),
        };
        if let RunOutcome::Completed(_) = outcome {
            runner.finish(&self.name, plugin, entrypoint)?;
        }
        Ok(outcome)
    }

    fn refresh_widget(&mut self) {
        if let Some(plugin) = &self.plugin {
            self.widget = plugin.widget().unwrap_or_else(|error| {
                Some(Widget::error(&self.name, &error))
            });
        }
    }

    fn settings_seed(&self) -> Fallible<String> {
        match self.plugin.as_ref().map(Plugin::settings) {
            Some(settings) if !settings.is_empty() => {
                Ok(toml::to_string(settings)?)
            }
            _ => Ok(format!("# {} declares no settings\n", self.name)),
        }
    }
}

/// Everything one load of the config and vault produces, and every
/// operation gnosis offers on it. Both the CLI and the TUI drive
/// plugins only through here.
pub struct Session {
    config_file: PathBuf,
    runner: Runner,
    entries: Vec<PluginEntry>,
}

impl Session {
    pub fn new(
        config_file: PathBuf,
        runner: Runner,
        entries: Vec<PluginEntry>,
    ) -> Session {
        Session {
            config_file,
            runner,
            entries,
        }
    }

    pub fn entries(&self) -> &[PluginEntry] {
        &self.entries
    }

    pub fn find(&self, name: &str) -> Fallible<usize> {
        if let Some(index) = self.entries.iter().position(|e| e.name == name) {
            return Ok(index);
        }
        let names: Vec<&str> =
            self.entries.iter().map(PluginEntry::name).collect();
        Err(
            format!("no plugin named {name}; have: {}", names.join(", "))
                .into(),
        )
    }

    /// Completes due runs that need no input; ones that ask
    /// something wait on their entry until launched.
    pub fn start_due(&mut self) -> Fallible<()> {
        for entry in &mut self.entries {
            entry.start_if_due(&mut self.runner)?;
        }
        Ok(())
    }

    pub fn error_lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(PluginEntry::error_line)
            .collect()
    }

    pub fn status_lines(&self) -> Vec<String> {
        let width = self
            .entries
            .iter()
            .map(|e| e.name.len())
            .max()
            .unwrap_or(0);
        self.entries
            .iter()
            .map(|entry| {
                let status = match (&entry.plugin, &entry.error) {
                    (_, Some(error)) => format!("broken: {error}"),
                    (Some(plugin), None)
                        if self.runner.is_due(&entry.name, plugin) =>
                    {
                        "due".into()
                    }
                    _ => String::new(),
                };
                format!("{:width$}  {status}", entry.name)
                    .trim_end()
                    .into()
            })
            .collect()
    }

    pub fn launch(
        &mut self,
        index: usize,
        entrypoint: Entrypoint,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        self.entries[index].launch(entrypoint, &mut self.runner, conversation)
    }

    /// Like `launch`, by name, for the shell: an abort is an error.
    pub fn invoke(
        &mut self,
        plugin: &str,
        entrypoint: Entrypoint,
        conversation: &mut impl Conversation,
    ) -> Fallible<Vec<String>> {
        let index = self.find(plugin)?;
        match self.launch(index, entrypoint, conversation)? {
            RunOutcome::Completed(output) => Ok(output),
            RunOutcome::Aborted => Err("aborted".into()),
        }
    }

    pub fn command(
        &mut self,
        command: PluginCommand,
        conversation: &mut impl Conversation,
    ) -> Fallible<Vec<String>> {
        let index = self.find(&command.plugin)?;
        let commands = self.entries[index].loaded()?.commands()?;
        let name = match command.command {
            None => return Ok(usage(&command.plugin, &commands)),
            Some(name) if !commands.contains_key(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(&command.plugin, &commands));
                return Err(lines.join("\n").into());
            }
            Some(name) => name,
        };
        let entrypoint = Entrypoint::Command {
            name,
            args: command.args,
        };
        self.invoke(&command.plugin, entrypoint, conversation)
    }

    pub fn widget(&mut self, index: usize) -> Option<Widget> {
        self.entries[index].refresh_widget();
        self.entries[index].panel()
    }

    pub fn refresh_widgets(&mut self) {
        for entry in &mut self.entries {
            entry.refresh_widget();
        }
    }

    /// Opens `<plugin>.toml` in the editor, seeded with the resolved
    /// settings when missing, then reloads the plugin.
    pub fn edit_settings(
        &mut self,
        index: usize,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        let entry = &self.entries[index];
        let path = PluginSource::settings_path(&entry.source);
        DataFile::new(path.clone()).create_new(&entry.settings_seed()?)?;
        conversation.edit(&path)?;
        let source = PluginSource::read(&entry.source)?;
        self.entries[index] = self.runner.load(&source)?;
        Ok(())
    }

    pub fn edit_config(
        &self,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        let path = &self.config_file;
        DataFile::new(path.clone()).create_new(Config::TEMPLATE)?;
        Ok(conversation.edit(path)?)
    }
}

fn usage(plugin: &str, commands: &BTreeMap<String, String>) -> Vec<String> {
    if commands.is_empty() {
        return vec![format!("{plugin} has no commands")];
    }
    let width = commands.keys().map(String::len).max().unwrap_or(0);
    let mut lines = vec![format!("usage: gnosis {plugin} <command>")];
    lines.extend(
        commands
            .iter()
            .map(|(name, help)| format!("  {name:width$}  {help}")),
    );
    lines
}
