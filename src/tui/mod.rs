mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::host::Entrypoint;
use crate::session::{PluginEntry, Session};
use screen::{BrowseAction, BrowseView, FocusedPane, PluginRow};
use tile::DashboardTile;

pub enum BrowseExit {
    Quit,
    Restart,
}

/// The interactive front end over a Session: a plugin list and a
/// dashboard of widgets. Editing the global config ends the browse
/// with `Restart` so the caller gathers a fresh session.
pub struct Browser<'a> {
    screen: &'a mut Screen,
    session: Session,
    selected: usize,
    pane: FocusedPane,
}

impl Browser<'_> {
    pub fn new(screen: &mut Screen, session: Session) -> Browser<'_> {
        Browser {
            screen,
            session,
            selected: 0,
            pane: FocusedPane::Plugins,
        }
    }

    pub fn browse(&mut self) -> Fallible<BrowseExit> {
        self.session.start_due()?;
        self.session.refresh_widgets();
        loop {
            let entries = self.session.entries();
            let rows: Vec<PluginRow> = entries
                .iter()
                .map(|entry| PluginRow {
                    name: entry.name(),
                    waiting: entry.is_waiting(),
                    broken: entry.is_broken(),
                })
                .collect();
            let tiles = Self::tiles(entries);
            let view = BrowseView {
                rows: &rows,
                tiles: &tiles,
                selected: self.selected,
                pane: self.pane,
            };
            match self.screen.browse(&view)? {
                BrowseAction::Quit => return Ok(BrowseExit::Quit),
                BrowseAction::Select(entry) => self.selected = entry,
                BrowseAction::SwitchPane => self.switch_pane(&tiles),
                BrowseAction::Enter => self.launch(),
                BrowseAction::Settings => {
                    if !entries.is_empty() {
                        self.session
                            .edit_settings(self.selected, self.screen)?;
                        self.session.refresh_widgets();
                    }
                }
                BrowseAction::Config => {
                    self.session.edit_config(self.screen)?;
                    return Ok(BrowseExit::Restart);
                }
            }
        }
    }

    fn tiles(entries: &[PluginEntry]) -> Vec<DashboardTile> {
        entries
            .iter()
            .enumerate()
            .filter_map(|(entry, plugin)| {
                plugin
                    .panel()
                    .map(|widget| DashboardTile { entry, widget })
            })
            .collect()
    }

    fn switch_pane(&mut self, tiles: &[DashboardTile]) {
        self.pane = match self.pane {
            FocusedPane::Dashboard => FocusedPane::Plugins,
            FocusedPane::Plugins => {
                let Some(first) = tiles.first() else { return };
                if !tiles.iter().any(|tile| tile.entry == self.selected) {
                    self.selected = first.entry;
                }
                FocusedPane::Dashboard
            }
        };
    }

    /// Failures land on the entry and show on its tile.
    fn launch(&mut self) {
        if self.selected >= self.session.entries().len() {
            return;
        }
        let entrypoint = match self.pane {
            FocusedPane::Plugins => Entrypoint::Run,
            FocusedPane::Dashboard => Entrypoint::Activate,
        };
        _ = self
            .session
            .launch(self.selected, entrypoint, self.screen);
        self.session.refresh_widgets();
    }
}
