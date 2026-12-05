use crate::Fallible;
use crate::host::{Plugin, PluginSource, Run, State, Step};
use crate::schedule::RunLog;
use crate::tui::{Action, Reply, Row, Screen};
use crate::vault::Vault;
use crate::widget::Widget;
use chrono::{DateTime, Local};
use std::path::Path;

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

    fn is_due(&self, name: &str, plugin: &Plugin) -> bool {
        plugin
            .cadence()
            .is_some_and(|cadence| self.runs.is_due(name, cadence, self.now))
    }

    fn start(&self, plugin: &Plugin) -> Fallible<Suspended> {
        let mut run = plugin.start()?;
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

    fn complete(&mut self, name: &str, plugin: &Plugin) -> Fallible<()> {
        self.vault
            .create_new_files(plugin.take_pending_files())?;
        self.vault
            .state_file(name)
            .save_json(&plugin.state())?;
        self.runs.record(name, self.now);
        self.vault.runs_file().save_json(&self.runs)
    }
}

struct Suspended {
    run: Run,
    step: Step,
}

enum Outcome {
    Completed,
    Aborted,
}

impl Suspended {
    fn converse(
        mut self,
        title: &str,
        plugin: &Plugin,
        runner: &Runner,
        screen: &mut Screen,
    ) -> Fallible<Outcome> {
        loop {
            let answer = match &self.step {
                Step::Done => return Ok(Outcome::Completed),
                Step::Ask(question) => match screen.ask(title, question)? {
                    Reply::Answer(text) => Some(text),
                    Reply::Abort => {
                        plugin.abort(&self.run);
                        return Ok(Outcome::Aborted);
                    }
                },
                Step::Open(path) => {
                    screen.edit(path)?;
                    None
                }
            };
            self.step = runner.advance(plugin, &mut self.run, answer)?;
        }
    }
}

pub struct PluginEntry {
    name: String,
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
                step: Step::Done, ..
            }) => runner.complete(&self.name, plugin)?,
            Ok(suspended) => {
                self.suspended = Some(suspended);
                self.due = true;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        Ok(())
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
            Ok(Outcome::Completed) => {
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

pub struct App {
    screen: Screen,
    runner: Runner,
    entries: Vec<PluginEntry>,
    selected: usize,
}

impl App {
    pub fn new(
        screen: Screen,
        runner: Runner,
        entries: Vec<PluginEntry>,
    ) -> App {
        App {
            screen,
            runner,
            entries,
            selected: 0,
        }
    }

    pub fn browse(&mut self) -> Fallible<()> {
        if let Some(entry) = self.entries.first_mut() {
            entry.refresh_widget();
        }
        loop {
            let rows: Vec<Row> =
                self.entries.iter().map(PluginEntry::row).collect();
            let panel = self
                .entries
                .get(self.selected)
                .and_then(PluginEntry::panel);
            let previous = self.selected;
            match self
                .screen
                .browse(&rows, self.selected, panel.as_ref())?
            {
                Action::Quit => return Ok(()),
                Action::Up => self.selected = self.selected.saturating_sub(1),
                Action::Down => {
                    self.selected = (self.selected + 1)
                        .min(self.entries.len().saturating_sub(1))
                }
                Action::Enter => {
                    if let Some(entry) = self.entries.get_mut(self.selected) {
                        entry.launch(&mut self.runner, &mut self.screen)?;
                    }
                }
            }
            if self.selected != previous {
                self.entries[self.selected].refresh_widget();
            }
        }
    }
}
