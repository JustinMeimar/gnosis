use crate::Fallible;
use crate::data_file::DataFile;
use crate::environment::Config;
use crate::host::{
    CommandDeclaration, Entrypoint, JsonTable, Plugin, PluginRequest,
    PluginRun, PluginSource, PluginState, PluginStatus, RunStep,
};
use crate::schedule::RunLog;
use crate::vault::Vault;
use crate::widget::Widget;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use std::io;
use std::mem;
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
/// time, and the plugin roster runs see through `g.plugins`.
pub struct Runner {
    vault: Vault,
    runs: RunLog,
    now: DateTime<Local>,
    roster: Vec<PluginStatus>,
}

impl Runner {
    pub fn new(vault: Vault, runs: RunLog, now: DateTime<Local>) -> Runner {
        Runner {
            vault,
            runs,
            now,
            roster: Vec::new(),
        }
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
        let Some(mut run) = plugin.start(entrypoint, &self.roster)? else {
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

/// One discovered plugin and how far it got.
pub struct PluginEntry {
    name: String,
    source: PathBuf,
    load: PluginLoad,
}

enum PluginLoad {
    Disabled,
    Broken(String),
    Loaded(Box<LoadedPlugin>),
}

/// A plugin that loaded, the state of its latest run, and its
/// latest widget.
struct LoadedPlugin {
    plugin: Plugin,
    run: RunState,
    widget: Option<Widget>,
}

/// `Waiting` holds a scheduled run that is due and paused on the
/// user; `Failed` holds the error of the last run.
enum RunState {
    Idle,
    Waiting(SuspendedRun),
    Failed(String),
}

impl PluginEntry {
    fn load(
        source: &PluginSource,
        vault_root: &Path,
        state: JsonTable,
    ) -> PluginEntry {
        let load = match Plugin::load(source, vault_root, state) {
            Ok(plugin) => PluginLoad::Loaded(Box::new(LoadedPlugin {
                plugin,
                run: RunState::Idle,
                widget: None,
            })),
            Err(error) => PluginLoad::Broken(error.to_string()),
        };
        PluginEntry {
            name: source.name.clone(),
            source: source.path.clone(),
            load,
        }
    }

    pub fn disabled(source: &PluginSource) -> PluginEntry {
        PluginEntry {
            name: source.name.clone(),
            source: source.path.clone(),
            load: PluginLoad::Disabled,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn state(&self) -> PluginState {
        let broken = |error: &String| PluginState::Broken {
            error: error.clone(),
        };
        match &self.load {
            PluginLoad::Disabled => PluginState::Disabled,
            PluginLoad::Broken(error) => broken(error),
            PluginLoad::Loaded(loaded) => match &loaded.run {
                RunState::Idle => PluginState::Ready,
                RunState::Waiting(_) => PluginState::Waiting,
                RunState::Failed(error) => broken(error),
            },
        }
    }

    fn status(&self) -> PluginStatus {
        PluginStatus {
            name: self.name.clone(),
            state: self.state(),
        }
    }

    fn is_enabled(&self) -> bool {
        !matches!(self.load, PluginLoad::Disabled)
    }

    fn plugin(&self) -> Option<&Plugin> {
        match &self.load {
            PluginLoad::Loaded(loaded) => Some(&loaded.plugin),
            _ => None,
        }
    }

    fn loaded(&self) -> Fallible<&Plugin> {
        match &self.load {
            PluginLoad::Loaded(loaded) => Ok(&loaded.plugin),
            PluginLoad::Broken(error) => {
                Err(format!("{}: {error}", self.name).into())
            }
            PluginLoad::Disabled => {
                Err(format!("{} is disabled", self.name).into())
            }
        }
    }

    fn error(&self) -> Option<String> {
        match self.state() {
            PluginState::Broken { error } => Some(error),
            _ => None,
        }
    }

    fn error_line(&self) -> Option<String> {
        self.error()
            .map(|error| format!("{}: {error}", self.name))
    }

    fn take_plugin_requests(&self) -> Vec<PluginRequest> {
        self.plugin()
            .map(Plugin::take_plugin_requests)
            .unwrap_or_default()
    }

    /// The commands bound to keys, which run on the focused row of
    /// this entry's widget.
    pub fn key_bindings(&self) -> Vec<(char, String)> {
        let Some(plugin) = self.plugin() else {
            return Vec::new();
        };
        plugin
            .commands()
            .iter()
            .filter_map(|(name, declaration)| {
                Some((declaration.key?, name.clone()))
            })
            .collect()
    }

    /// The widget to show: the error if the plugin is broken.
    pub fn panel(&self) -> Option<Widget> {
        match (&self.load, self.error()) {
            (_, Some(error)) => Some(Widget::error(&self.name, &error)),
            (PluginLoad::Loaded(loaded), None) => loaded.widget.clone(),
            _ => None,
        }
    }

    fn start_if_due(&mut self, runner: &mut Runner) -> Fallible<()> {
        let PluginLoad::Loaded(loaded) = &mut self.load else {
            return Ok(());
        };
        if matches!(loaded.run, RunState::Waiting(_))
            || !runner.is_due(&self.name, &loaded.plugin)
        {
            return Ok(());
        }
        match runner.start(&loaded.plugin, &Entrypoint::Run) {
            Ok(
                None
                | Some(SuspendedRun {
                    step: RunStep::Done(_),
                    ..
                }),
            ) => runner.finish(&self.name, &loaded.plugin, &Entrypoint::Run)?,
            Ok(Some(suspended)) => loaded.run = RunState::Waiting(suspended),
            Err(error) => loaded.run = RunState::Failed(error.to_string()),
        }
        Ok(())
    }

    fn launch(
        &mut self,
        entrypoint: Entrypoint,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        self.loaded()?;
        let PluginLoad::Loaded(loaded) = &mut self.load else {
            unreachable!("loaded() checked the plugin loaded");
        };
        loaded.launch(&self.name, &entrypoint, runner, conversation)
    }

    fn refresh_widget(&mut self, roster: &[PluginStatus]) {
        if let PluginLoad::Loaded(loaded) = &mut self.load {
            loaded.widget =
                loaded.plugin.widget(roster).unwrap_or_else(|error| {
                    Some(Widget::error(&self.name, &error))
                });
        }
    }

    fn settings_seed(&self) -> Fallible<String> {
        match self.plugin().map(Plugin::settings) {
            Some(settings) if !settings.is_empty() => {
                Ok(toml::to_string(settings)?)
            }
            _ => Ok(format!("# {} declares no settings\n", self.name)),
        }
    }
}

impl LoadedPlugin {
    /// Runs an entrypoint to completion, resuming the waiting
    /// scheduled run for `Run`. A failure becomes the run state so
    /// the dashboard shows it, and is also returned.
    fn launch(
        &mut self,
        name: &str,
        entrypoint: &Entrypoint,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        let resumed =
            match (entrypoint, mem::replace(&mut self.run, RunState::Idle)) {
                (Entrypoint::Run, RunState::Waiting(suspended)) => {
                    Some(suspended)
                }
                (_, RunState::Waiting(suspended)) => {
                    self.run = RunState::Waiting(suspended);
                    None
                }
                _ => None,
            };
        let outcome =
            self.complete(name, resumed, entrypoint, runner, conversation);
        if let Err(error) = &outcome {
            self.run = RunState::Failed(error.to_string());
        }
        outcome
    }

    fn complete(
        &self,
        name: &str,
        resumed: Option<SuspendedRun>,
        entrypoint: &Entrypoint,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<RunOutcome> {
        let suspended = match resumed {
            Some(suspended) => Some(suspended),
            None => runner.start(&self.plugin, entrypoint)?,
        };
        let outcome = match suspended {
            Some(suspended) => {
                suspended.converse(name, &self.plugin, runner, conversation)?
            }
            None => RunOutcome::Completed(Vec::new()),
        };
        if let RunOutcome::Completed(_) = outcome {
            runner.finish(name, &self.plugin, entrypoint)?;
        }
        Ok(outcome)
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
    pub fn start_due(
        &mut self,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        for index in 0..self.entries.len() {
            self.sync_roster();
            let entry = &mut self.entries[index];
            entry.start_if_due(&mut self.runner)?;
            match entry.state() {
                PluginState::Waiting => {}
                PluginState::Ready => {
                    let requests = entry.take_plugin_requests();
                    self.fulfil(requests, conversation)?;
                }
                _ => _ = entry.take_plugin_requests(),
            }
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
                let due = entry.plugin().is_some_and(|plugin| {
                    self.runner.is_due(&entry.name, plugin)
                });
                let status = match entry.state() {
                    PluginState::Disabled => "disabled".into(),
                    PluginState::Broken { error } => format!("broken: {error}"),
                    PluginState::Waiting => "waiting".into(),
                    PluginState::Ready if due => "due".into(),
                    PluginState::Ready => String::new(),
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
        self.sync_roster();
        let entry = &mut self.entries[index];
        let outcome = entry.launch(entrypoint, &mut self.runner, conversation);
        let requests = entry.take_plugin_requests();
        if let Ok(RunOutcome::Completed(_)) = outcome {
            self.fulfil(requests, conversation)?;
        }
        outcome
    }

    /// Records the choice in the config's `disabled` list and loads
    /// or unloads the plugin to match.
    pub fn set_enabled(&mut self, plugin: &str, enabled: bool) -> Fallible<()> {
        let index = self.find(plugin)?;
        let config = DataFile::new(self.config_file.clone());
        let text = config.read_text()?.unwrap_or_default();
        config.write_text(&Config::with_plugin_enabled(
            &text, plugin, enabled,
        )?)?;
        if self.entries[index].is_enabled() != enabled {
            self.reload(index, enabled)?;
        }
        Ok(())
    }

    fn fulfil(
        &mut self,
        requests: Vec<PluginRequest>,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        for request in requests {
            match request {
                PluginRequest::Enable { plugin, enabled } => {
                    self.set_enabled(&plugin, enabled)?
                }
                PluginRequest::Configure { plugin } => {
                    let index = self.find(&plugin)?;
                    self.edit_settings(index, conversation)?
                }
            }
        }
        Ok(())
    }

    fn sync_roster(&mut self) {
        self.runner.roster =
            self.entries.iter().map(PluginEntry::status).collect();
    }

    fn reload(&mut self, index: usize, enabled: bool) -> Fallible<()> {
        let source = PluginSource::read(&self.entries[index].source)?;
        self.entries[index] = match enabled {
            true => self.runner.load(&source)?,
            false => PluginEntry::disabled(&source),
        };
        Ok(())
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
        let commands = self.entries[index].loaded()?.commands();
        let name = match command.command {
            None => return Ok(usage(&command.plugin, commands)),
            Some(name) if !commands.contains_key(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(&command.plugin, commands));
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
        self.sync_roster();
        self.entries[index].refresh_widget(&self.runner.roster);
        self.entries[index].panel()
    }

    pub fn refresh_widgets(&mut self) {
        self.sync_roster();
        for entry in &mut self.entries {
            entry.refresh_widget(&self.runner.roster);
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
        self.reload(index, self.entries[index].is_enabled())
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
