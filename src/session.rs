use crate::Fallible;
use crate::environment::{Config, Environment};
use crate::plugin::{
    CommandDeclaration, Entrypoint, Interaction, Plugin, PluginRequest,
    PluginSource, PluginState, PluginStatus, RunLog, RunStep, SuspendedRun,
};
use crate::vault::{self, Vault};
use crate::widget::Widget;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};

/// Where a suspended run asks its questions and opens its files:
/// the TUI when browsing, the terminal when run from the shell.
pub trait Conversation {
    fn ask(
        &mut self,
        title: &str,
        question: &str,
    ) -> io::Result<Option<String>>;
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<Option<String>>;
    fn edit(&mut self, path: &Path) -> io::Result<()>;
}

/// Drives plugin runs and commits their results: writes created
/// files, saves plugin state, and records completed scheduled runs
/// in the RunLog. Holds a single `now` so one invocation sees one
/// time.
struct Runner {
    vault: Vault,
    runs: RunLog,
    now: DateTime<Local>,
}

impl Runner {
    fn load(
        &self,
        source: &PluginSource,
        enabled: bool,
    ) -> Fallible<PluginLoad> {
        if !enabled {
            return Ok(PluginLoad::Disabled);
        }
        let state =
            vault::load_json_or_default(&self.vault.state_file(&source.name))?;
        Ok(match source.load(self.vault.root(), state) {
            Ok(plugin) => PluginLoad::Loaded(Box::new(LoadedPlugin {
                plugin,
                run: RunState::Idle,
            })),
            Err(error) => PluginLoad::Broken(error.to_string()),
        })
    }

    fn is_due(&self, name: &str, plugin: &Plugin) -> bool {
        plugin
            .cadence
            .is_some_and(|cadence| self.runs.is_due(name, cadence, self.now))
    }

    fn start(
        &self,
        plugin: &Plugin,
        entrypoint: &Entrypoint,
        roster: &[PluginStatus],
    ) -> Fallible<RunStep> {
        self.flush_before_open(plugin, plugin.start(entrypoint, roster)?)
    }

    fn flush_before_open(
        &self,
        plugin: &Plugin,
        step: RunStep,
    ) -> Fallible<RunStep> {
        if let RunStep::Waiting(run) = &step
            && matches!(run.interaction, Interaction::Open(_))
        {
            self.vault
                .create_new_files(plugin.take_pending_files())?;
        }
        Ok(step)
    }

    fn complete(
        &mut self,
        name: &str,
        plugin: &Plugin,
        entrypoint: &Entrypoint,
        mut step: RunStep,
        conversation: &mut impl Conversation,
    ) -> Fallible<Option<Vec<String>>> {
        loop {
            let run = match step {
                RunStep::Done(output) => {
                    self.finish(name, plugin, entrypoint)?;
                    return Ok(Some(output));
                }
                RunStep::Waiting(run) => run,
            };
            let answer = match &run.interaction {
                Interaction::Ask(question) => {
                    conversation.ask(name, question)?
                }
                Interaction::Choose { prompt, options } => {
                    conversation.choose(name, prompt, options)?
                }
                Interaction::Open(path) => {
                    conversation.edit(path)?;
                    step = self
                        .flush_before_open(plugin, plugin.resume(run, None)?)?;
                    continue;
                }
            };
            let Some(answer) = answer else {
                plugin.abort(run);
                return Ok(None);
            };
            step = self
                .flush_before_open(plugin, plugin.resume(run, Some(answer))?)?;
        }
    }

    fn finish(
        &mut self,
        name: &str,
        plugin: &Plugin,
        entrypoint: &Entrypoint,
    ) -> Fallible<()> {
        self.vault
            .create_new_files(plugin.take_pending_files())?;
        vault::save_json(&self.vault.state_file(name), &plugin.state())?;
        if let Entrypoint::Run = entrypoint {
            self.runs.record(name, self.now);
            vault::save_json(&self.vault.runs_file(), &self.runs)?;
        }
        Ok(())
    }
}

/// One discovered plugin and how far it got.
pub struct PluginEntry {
    source: PluginSource,
    load: PluginLoad,
    widget: Option<Widget>,
}

enum PluginLoad {
    Disabled,
    Broken(String),
    Loaded(Box<LoadedPlugin>),
}

struct LoadedPlugin {
    plugin: Plugin,
    run: RunState,
}

/// `Waiting` holds a scheduled run that is due and paused on the
/// user; `Failed` holds the error of the last run.
enum RunState {
    Idle,
    Waiting(SuspendedRun),
    Failed(String),
}

impl PluginEntry {
    pub fn name(&self) -> &str {
        &self.source.name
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
                RunState::Waiting(..) => PluginState::Waiting,
                RunState::Failed(error) => broken(error),
            },
        }
    }

    fn status(&self) -> PluginStatus {
        PluginStatus {
            name: self.source.name.clone(),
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

    fn loaded(&mut self) -> Fallible<&mut LoadedPlugin> {
        match &mut self.load {
            PluginLoad::Loaded(loaded) => Ok(loaded),
            PluginLoad::Broken(error) => {
                Err(format!("{}: {error}", self.source.name).into())
            }
            PluginLoad::Disabled => {
                Err(format!("{} is disabled", self.source.name).into())
            }
        }
    }

    fn error_line(&self) -> Option<String> {
        match self.state() {
            PluginState::Broken { error } => {
                Some(format!("{}: {error}", self.name()))
            }
            _ => None,
        }
    }

    /// The commands bound to keys, which run on the focused row of
    /// this entry's widget.
    pub fn key_bindings(&self) -> Vec<(char, String)> {
        let Some(plugin) = self.plugin() else {
            return Vec::new();
        };
        plugin
            .commands
            .iter()
            .filter_map(|(name, declaration)| {
                Some((declaration.key?, name.clone()))
            })
            .collect()
    }

    pub fn panel(&self) -> Option<&Widget> {
        self.widget.as_ref()
    }

    fn scheduled_requests(
        &mut self,
        runner: &mut Runner,
        roster: &[PluginStatus],
    ) -> Fallible<Vec<PluginRequest>> {
        let PluginLoad::Loaded(loaded) = &mut self.load else {
            return Ok(Vec::new());
        };
        if matches!(loaded.run, RunState::Waiting(_)) {
            return Ok(Vec::new());
        }
        let name = &self.source.name;
        if runner.is_due(name, &loaded.plugin) {
            loaded.run =
                match runner.start(&loaded.plugin, &Entrypoint::Run, roster) {
                    Ok(RunStep::Waiting(run)) => RunState::Waiting(run),
                    Ok(RunStep::Done(_)) => {
                        runner.finish(
                            name,
                            &loaded.plugin,
                            &Entrypoint::Run,
                        )?;
                        RunState::Idle
                    }
                    Err(error) => RunState::Failed(error.to_string()),
                };
        }
        Ok(match &loaded.run {
            RunState::Idle => loaded.plugin.take_plugin_requests(),
            RunState::Waiting(_) => Vec::new(),
            RunState::Failed(_) => {
                loaded.plugin.take_plugin_requests();
                Vec::new()
            }
        })
    }

    fn refresh_widget(&mut self, roster: &[PluginStatus]) {
        let rendered = self.plugin().and_then(|plugin| {
            plugin.widget(roster).unwrap_or_else(|error| {
                Some(Widget::error(self.name(), &error))
            })
        });
        self.widget = match self.state() {
            PluginState::Broken { error } => {
                Some(Widget::error(self.name(), &error))
            }
            _ => rendered,
        };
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
    pub fn load(environment: &Environment) -> Fallible<Session> {
        let config_dir = environment.config_dir()?;
        let config_file = config_dir.join("config.toml");
        let config_text = vault::read_text(&config_file)?.unwrap_or_default();
        let config: Config = toml::from_str(&config_text)?;
        let vault = Vault::new(environment.vault_root(&config)?);
        if !vault.root().is_dir() {
            return Err(format!(
                "vault is not a directory: {}",
                vault.root().display()
            )
            .into());
        }
        let runs = vault::load_json_or_default(&vault.runs_file())?;
        let runner = Runner {
            vault,
            runs,
            now: Local::now(),
        };
        let mut entries = Vec::new();
        for source in PluginSource::discover(&config_dir.join("plugins"))? {
            let enabled = !config.disabled.contains(&source.name);
            let load = runner.load(&source, enabled)?;
            entries.push(PluginEntry {
                source,
                load,
                widget: None,
            });
        }
        Ok(Session {
            config_file,
            runner,
            entries,
        })
    }

    pub fn entries(&self) -> &[PluginEntry] {
        &self.entries
    }

    pub fn find(&self, name: &str) -> Fallible<usize> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.name() == name)
        {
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
            let roster = self.roster();
            let requests = self.entries[index]
                .scheduled_requests(&mut self.runner, &roster)?;
            self.fulfil(requests, conversation)?;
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
            .map(|entry| entry.name().len())
            .max()
            .unwrap_or(0);
        self.entries
            .iter()
            .map(|entry| {
                let due = entry.plugin().is_some_and(|plugin| {
                    self.runner.is_due(entry.name(), plugin)
                });
                let status = match entry.state() {
                    PluginState::Disabled => "disabled".into(),
                    PluginState::Broken { error } => format!("broken: {error}"),
                    PluginState::Waiting => "waiting".into(),
                    PluginState::Ready if due => "due".into(),
                    PluginState::Ready => String::new(),
                };
                format!("{:width$}  {status}", entry.source.name)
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
    ) -> Fallible<Vec<String>> {
        let roster = self.roster();
        let entry = &mut self.entries[index];
        let name = entry.source.name.clone();
        let loaded = entry.loaded()?;
        let step = match mem::replace(&mut loaded.run, RunState::Idle) {
            RunState::Waiting(run) if matches!(entrypoint, Entrypoint::Run) => {
                Ok(RunStep::Waiting(run))
            }
            previous => {
                if matches!(previous, RunState::Waiting(..)) {
                    loaded.run = previous;
                }
                self.runner.start(&loaded.plugin, &entrypoint, &roster)
            }
        };
        let outcome = step.and_then(|step| {
            self.runner.complete(
                &name,
                &loaded.plugin,
                &entrypoint,
                step,
                conversation,
            )
        });
        if let Err(error) = &outcome {
            loaded.run = RunState::Failed(error.to_string());
        }
        let requests = loaded.plugin.take_plugin_requests();
        let output = outcome?.ok_or("aborted")?;
        self.fulfil(requests, conversation)?;
        Ok(output)
    }

    /// Records the choice in the config's `disabled` list and loads
    /// or unloads the plugin to match.
    pub fn set_enabled(&mut self, plugin: &str, enabled: bool) -> Fallible<()> {
        let index = self.find(plugin)?;
        let text = vault::read_text(&self.config_file)?.unwrap_or_default();
        vault::write_text(
            &self.config_file,
            &Config::with_plugin_enabled(&text, plugin, enabled)?,
        )?;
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

    fn roster(&self) -> Vec<PluginStatus> {
        self.entries.iter().map(PluginEntry::status).collect()
    }

    fn reload(&mut self, index: usize, enabled: bool) -> Fallible<()> {
        let entry = &mut self.entries[index];
        entry.load = self.runner.load(&entry.source, enabled)?;
        entry.widget = None;
        Ok(())
    }

    pub fn commands(
        &mut self,
        index: usize,
    ) -> Fallible<&BTreeMap<String, CommandDeclaration>> {
        Ok(&self.entries[index].loaded()?.plugin.commands)
    }

    pub fn widget(&mut self, index: usize) -> Option<&Widget> {
        let roster = self.roster();
        self.entries[index].refresh_widget(&roster);
        self.entries[index].panel()
    }

    pub fn refresh_widgets(&mut self) {
        let roster = self.roster();
        for entry in &mut self.entries {
            entry.refresh_widget(&roster);
        }
    }

    /// Reload the manifest and module after the editor closes.
    pub fn edit_settings(
        &mut self,
        index: usize,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        let entry = &self.entries[index];
        let path = entry.source.manifest_path();
        vault::create_new(&path, "")?;
        conversation.edit(&path)?;
        self.reload(index, self.entries[index].is_enabled())
    }

    pub fn edit_config(
        &self,
        conversation: &mut impl Conversation,
    ) -> Fallible<()> {
        let path = &self.config_file;
        vault::create_new(path, &toml::to_string(&Config::default())?)?;
        Ok(conversation.edit(path)?)
    }
}
