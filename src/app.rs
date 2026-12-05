use crate::Fallible;
use crate::data_file::DataFile;
use crate::environment::{Config, Invocation};
use crate::host::{Hook, Plugin, PluginSource, Run, State, Step};
use crate::schedule::RunLog;
use crate::tui::{Action, Pane, Row, Screen, Tile, View};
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
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<Reply>;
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

    fn start(
        &self,
        plugin: &Plugin,
        hook: Hook,
    ) -> Fallible<Option<Suspended>> {
        match plugin.start(hook)? {
            Some(run) => self.begin(plugin, run).map(Some),
            None => Ok(None),
        }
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
            let reply = match step {
                Step::Done(output) => return Ok(Outcome::Completed(output)),
                Step::Ask(question) => conversation.ask(title, &question)?,
                Step::Choose { prompt, options } => {
                    conversation.choose(title, &prompt, &options)?
                }
                Step::Open(path) => {
                    conversation.edit(&path)?;
                    step = runner.advance(plugin, &mut run, None)?;
                    continue;
                }
            };
            let answer = match reply {
                Reply::Answer(text) => Some(text),
                Reply::Abort => {
                    plugin.abort(&run);
                    return Ok(Outcome::Aborted);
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
        match runner.start(plugin, Hook::Run) {
            Ok(
                None
                | Some(Suspended {
                    step: Step::Done(_),
                    ..
                }),
            ) => runner.complete(&self.name, plugin)?,
            Ok(Some(suspended)) => {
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

    /// Runs `run` (resuming a due run if one is waiting) or the
    /// widget's `activate`. Only `run` counts toward the schedule.
    fn launch(
        &mut self,
        hook: Hook,
        runner: &mut Runner,
        screen: &mut Screen,
    ) -> Fallible<()> {
        let Some(plugin) = &self.plugin else {
            return Ok(());
        };
        self.error = None;
        let waiting = match hook {
            Hook::Run => self.suspended.take(),
            Hook::Activate => None,
        };
        let suspended = match waiting {
            Some(suspended) => Ok(Some(suspended)),
            None => runner.start(plugin, hook),
        };
        let outcome = suspended.and_then(|suspended| match suspended {
            Some(suspended) => suspended
                .converse(&self.name, plugin, runner, screen)
                .map(Some),
            None => Ok(None),
        });
        match (outcome, hook) {
            (Ok(Some(Outcome::Completed(_))), Hook::Run) => {
                runner.complete(&self.name, plugin)?;
                self.due = false;
            }
            (Ok(Some(Outcome::Completed(_))), Hook::Activate) => {
                runner.commit(&self.name, plugin)?
            }
            (Ok(_), _) => {}
            (Err(error), _) => self.error = Some(error.to_string()),
        }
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
    pane: Pane,
}

impl App<'_> {
    pub fn new(screen: &mut Screen, session: Session) -> App<'_> {
        App {
            screen,
            session,
            selected: 0,
            pane: Pane::Plugins,
        }
    }

    pub fn browse(&mut self) -> Fallible<Exit> {
        self.refresh_widgets();
        loop {
            let entries = &self.session.entries;
            let rows: Vec<Row> = entries.iter().map(PluginEntry::row).collect();
            let tiles = self.tiles();
            let view = View {
                rows: &rows,
                tiles: &tiles,
                selected: self.selected,
                pane: self.pane,
            };
            match self.screen.browse(&view)? {
                Action::Quit => return Ok(Exit::Quit),
                Action::Select(entry) => self.selected = entry,
                Action::SwitchPane => self.switch_pane(&tiles),
                Action::Enter => self.launch()?,
                Action::Settings => self.edit_settings()?,
                Action::Config => {
                    self.edit_config()?;
                    return Ok(Exit::Restart);
                }
            }
        }
    }

    fn tiles(&self) -> Vec<Tile> {
        self.session
            .entries
            .iter()
            .enumerate()
            .filter_map(|(entry, plugin)| {
                plugin.panel().map(|widget| Tile { entry, widget })
            })
            .collect()
    }

    fn switch_pane(&mut self, tiles: &[Tile]) {
        self.pane = match self.pane {
            Pane::Dashboard => Pane::Plugins,
            Pane::Plugins => {
                let Some(first) = tiles.first() else { return };
                if !tiles.iter().any(|tile| tile.entry == self.selected) {
                    self.selected = first.entry;
                }
                Pane::Dashboard
            }
        };
    }

    fn launch(&mut self) -> Fallible<()> {
        let hook = match self.pane {
            Pane::Plugins => Hook::Run,
            Pane::Dashboard => Hook::Activate,
        };
        if let Some(entry) = self.session.entries.get_mut(self.selected) {
            entry.launch(hook, &mut self.session.runner, self.screen)?;
        }
        self.refresh_widgets();
        Ok(())
    }

    fn refresh_widgets(&mut self) {
        for entry in &mut self.session.entries {
            entry.refresh_widget();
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
        self.refresh_widgets();
        Ok(())
    }

    fn edit_config(&mut self) -> Fallible<()> {
        let path = &self.session.config_file;
        DataFile::new(path.clone()).create_new(Config::TEMPLATE)?;
        Ok(self.screen.edit(path)?)
    }
}
