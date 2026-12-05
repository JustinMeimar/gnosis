use crate::Fallible;
use crate::data_file::DataFile;
use crate::environment::{Config, Invocation};
use crate::host::{Plugin, PluginSource, Run, State, Step};
use crate::schedule::RunLog;
use crate::tui::{Action, Row, Screen};
use crate::vault::Vault;
use crate::widget::Widget;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub enum Reply {
    Answer(String),
    Abort,
}

/// Where a suspended run asks its questions and opens its files:
/// the TUI when browsing, the terminal when run as a command.
pub trait Conversation {
    fn ask(&mut self, title: &str, question: &str) -> io::Result<Reply>;
    fn edit(&mut self, path: &Path) -> io::Result<()>;
}

/// Drives plugin runs and commits their results: writes created
/// files, saves plugin state, and records completion in the
/// RunLog. Holds a single `now` so one invocation sees one time.
pub struct Runner {
    vault: Vault,
    runs: RunLog,
    now: DateTime<Local>,
}

impl Runner {
    pub fn new(vault: Vault, runs: RunLog, now: DateTime<Local>) -> Runner {
        Runner { vault, runs, now }
    }

    pub fn load(&mut self, source: &PluginSource) -> Fallible<PluginEntry> {
        let state = self
            .vault
            .state_file(&source.name)
            .load_json()?
            .unwrap_or_default();
        let mut entry = PluginEntry::load(source, self.vault.root(), state);
        entry.start_if_due(self)?;
        Ok(entry)
    }

    fn is_due(&self, name: &str, plugin: &Plugin) -> bool {
        plugin
            .cadence()
            .is_some_and(|cadence| self.runs.is_due(name, cadence, self.now))
    }

    fn start(&self, plugin: &Plugin) -> Fallible<Suspended> {
        self.begin(plugin, plugin.start()?)
    }

    fn begin(&self, plugin: &Plugin, mut run: Run) -> Fallible<Suspended> {
        let step = self.advance(plugin, &mut run, None)?;
        Ok(Suspended { run, step })
    }

    fn advance(
        &self,
        plugin: &Plugin,
        run: &mut Run,
        answer: Option<String>,
    ) -> Fallible<Step> {
        let step = plugin.resume(run, answer)?;
        if let Step::Open(_) = step {
            self.vault
                .create_new_files(plugin.take_pending_files())?;
        }
        Ok(step)
    }

    fn commit(&self, name: &str, plugin: &Plugin) -> Fallible<()> {
        self.vault
            .create_new_files(plugin.take_pending_files())?;
        self.vault.state_file(name).save_json(&plugin.state())
    }

    fn complete(&mut self, name: &str, plugin: &Plugin) -> Fallible<()> {
        self.commit(name, plugin)?;
        self.runs.record(name, self.now);
        self.vault.runs_file().save_json(&self.runs)
    }
}

struct Suspended {
    run: Run,
    step: Step,
}

enum Outcome {
    Completed(Vec<String>),
    Aborted,
}

impl Suspended {
    fn converse(
        self,
        title: &str,
        plugin: &Plugin,
        runner: &Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<Outcome> {
        let Suspended { mut run, mut step } = self;
        loop {
            let answer = match step {
                Step::Done(output) => return Ok(Outcome::Completed(output)),
                Step::Ask(question) => {
                    match conversation.ask(title, &question)? {
                        Reply::Answer(text) => Some(text),
                        Reply::Abort => {
                            plugin.abort(&run);
                            return Ok(Outcome::Aborted);
                        }
                    }
                }
                Step::Open(path) => {
                    conversation.edit(&path)?;
                    None
                }
            };
            step = runner.advance(plugin, &mut run, answer)?;
        }
    }
}

pub struct PluginEntry {
    name: String,
    source: PathBuf,
    plugin: Option<Plugin>,
    suspended: Option<Suspended>,
    due: bool,
    error: Option<String>,
    widget: Option<Widget>,
}

impl PluginEntry {
    pub fn load(
        source: &PluginSource,
        vault_root: &Path,
        state: State,
    ) -> PluginEntry {
        let (plugin, error) = match Plugin::load(source, vault_root, state) {
            Ok(plugin) => (Some(plugin), None),
            Err(error) => (None, Some(error.to_string())),
        };
        PluginEntry {
            name: source.name.clone(),
            source: source.path.clone(),
            plugin,
            suspended: None,
            due: false,
            error,
            widget: None,
        }
    }

    pub fn error_line(&self) -> Option<String> {
        self.error
            .as_ref()
            .map(|error| format!("{}: {error}", self.name))
    }

    pub fn start_if_due(&mut self, runner: &mut Runner) -> Fallible<()> {
        let Some(plugin) = &self.plugin else {
            return Ok(());
        };
        if !runner.is_due(&self.name, plugin) {
            return Ok(());
        }
        match runner.start(plugin) {
            Ok(Suspended {
                step: Step::Done(_),
                ..
            }) => runner.complete(&self.name, plugin)?,
            Ok(suspended) => {
                self.suspended = Some(suspended);
                self.due = true;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        Ok(())
    }

    fn settings_path(&self) -> PathBuf {
        PluginSource::settings_path(&self.source)
    }

    fn settings_seed(&self) -> Fallible<String> {
        match self.plugin.as_ref().map(Plugin::settings) {
            Some(settings) if !settings.is_empty() => {
                Ok(toml::to_string(settings)?)
            }
            _ => Ok(format!("# {} declares no settings\n", self.name)),
        }
    }

    fn command(
        &self,
        invocation: Invocation,
        runner: &mut Runner,
        conversation: &mut impl Conversation,
    ) -> Fallible<Vec<String>> {
        let Some(plugin) = &self.plugin else {
            return Err(self.error_line().unwrap_or_default().into());
        };
        let commands = plugin.commands()?;
        let name = match invocation.command {
            None => return Ok(usage(&self.name, &commands)),
            Some(name) if !commands.contains_key(&name) => {
                let mut lines = vec![format!("no command named {name}")];
                lines.extend(usage(&self.name, &commands));
                return Err(lines.join("\n").into());
            }
            Some(name) => name,
        };
        let run = plugin.start_command(&name, invocation.args)?;
        let suspended = runner.begin(plugin, run)?;
        match suspended.converse(&self.name, plugin, runner, conversation)? {
            Outcome::Completed(output) => {
                runner.commit(&self.name, plugin)?;
                Ok(output)
            }
            Outcome::Aborted => Err("aborted".into()),
        }
    }

    fn launch(
        &mut self,
        runner: &mut Runner,
        screen: &mut Screen,
    ) -> Fallible<()> {
        let Some(plugin) = &self.plugin else {
            return Ok(());
        };
        self.error = None;
        let suspended = match self.suspended.take() {
            Some(suspended) => Ok(suspended),
            None => runner.start(plugin),
        };
        match suspended.and_then(|suspended| {
            suspended.converse(&self.name, plugin, runner, screen)
        }) {
            Ok(Outcome::Completed(_)) => {
                runner.complete(&self.name, plugin)?;
                self.due = false;
            }
            Ok(Outcome::Aborted) => {}
            Err(error) => self.error = Some(error.to_string()),
        }
        self.refresh_widget();
        Ok(())
    }

    fn row(&self) -> Row<'_> {
        Row {
            name: &self.name,
            due: self.due,
            broken: self.error.is_some(),
        }
    }

    fn panel(&self) -> Option<Widget> {
        match &self.error {
            Some(error) => Some(Widget::error(&self.name, error)),
            None => self.widget.clone(),
        }
    }

    fn refresh_widget(&mut self) {
        if let Some(plugin) = &self.plugin {
            self.widget = plugin.widget().unwrap_or_else(|error| {
                Some(Widget::error(&self.name, &error))
            });
        }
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

/// Everything one load of the config and vault produces. Editing
/// the global config throws a session away and gathers a new one.
pub struct Session {
    pub config_file: PathBuf,
    pub runner: Runner,
    pub entries: Vec<PluginEntry>,
}

impl Session {
    pub fn error_lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(PluginEntry::error_line)
            .collect()
    }

    pub fn command(
        &mut self,
        invocation: Invocation,
        conversation: &mut impl Conversation,
    ) -> Fallible<Vec<String>> {
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.name == invocation.plugin)
        else {
            let names: Vec<&str> =
                self.entries.iter().map(|e| e.name.as_str()).collect();
            return Err(format!(
                "no plugin named {}; have: {}",
                invocation.plugin,
                names.join(", ")
            )
            .into());
        };
        entry.command(invocation, &mut self.runner, conversation)
    }
}

pub enum Exit {
    Quit,
    Restart,
}

pub struct App<'a> {
    screen: &'a mut Screen,
    session: Session,
    selected: usize,
}

impl App<'_> {
    pub fn new(screen: &mut Screen, session: Session) -> App<'_> {
        App {
            screen,
            session,
            selected: 0,
        }
    }

    pub fn browse(&mut self) -> Fallible<Exit> {
        if let Some(entry) = self.session.entries.first_mut() {
            entry.refresh_widget();
        }
        loop {
            let entries = &self.session.entries;
            let rows: Vec<Row> = entries.iter().map(PluginEntry::row).collect();
            let panel = entries.get(self.selected).and_then(PluginEntry::panel);
            let previous = self.selected;
            match self
                .screen
                .browse(&rows, self.selected, panel.as_ref())?
            {
                Action::Quit => return Ok(Exit::Quit),
                Action::Up => self.selected = self.selected.saturating_sub(1),
                Action::Down => {
                    self.selected =
                        (self.selected + 1).min(entries.len().saturating_sub(1))
                }
                Action::Enter => {
                    if let Some(entry) =
                        self.session.entries.get_mut(self.selected)
                    {
                        entry.launch(&mut self.session.runner, self.screen)?;
                    }
                }
                Action::Settings => self.edit_settings()?,
                Action::Config => {
                    self.edit_config()?;
                    return Ok(Exit::Restart);
                }
            }
            if self.selected != previous {
                self.session.entries[self.selected].refresh_widget();
            }
        }
    }

    fn edit_settings(&mut self) -> Fallible<()> {
        let Some(entry) = self.session.entries.get_mut(self.selected) else {
            return Ok(());
        };
        let path = entry.settings_path();
        DataFile::new(path.clone()).create_new(&entry.settings_seed()?)?;
        self.screen.edit(&path)?;
        *entry = self
            .session
            .runner
            .load(&PluginSource::read(&entry.source)?)?;
        entry.refresh_widget();
        Ok(())
    }

    fn edit_config(&mut self) -> Fallible<()> {
        let path = &self.session.config_file;
        DataFile::new(path.clone()).create_new(Config::TEMPLATE)?;
        Ok(self.screen.edit(path)?)
    }
}
