mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::host::{Entrypoint, PluginState};
use crate::session::{PluginEntry, Session};
use screen::{BrowseAction, BrowseView};
use tile::DashboardTile;

pub enum BrowseExit {
    Quit,
    Restart,
}

/// The interactive front end over a Session: one dashboard of
/// plugin widgets, with focus on a row of one of them. Editing the
/// global config ends the browse with `Restart` so the caller
/// gathers a fresh session.
pub struct Browser<'a> {
    screen: &'a mut Screen,
    session: Session,
    focus: Option<usize>,
    cursor: usize,
}

impl Browser<'_> {
    pub fn new(screen: &mut Screen, session: Session) -> Browser<'_> {
        Browser {
            screen,
            session,
            focus: None,
            cursor: 0,
        }
    }

    pub fn browse(&mut self) -> Fallible<BrowseExit> {
        self.session.start_due(self.screen)?;
        self.session.refresh_widgets();
        loop {
            let tiles = Self::tiles(self.session.entries());
            if !tiles.iter().any(|tile| Some(tile.entry) == self.focus) {
                self.focus = tiles.first().map(|tile| tile.entry);
                self.cursor = 0;
            }
            let keys = match self.focus {
                Some(index) => self.session.entries()[index].key_bindings(),
                None => Vec::new(),
            };
            let view = BrowseView {
                tiles: &tiles,
                focus: self.focus,
                cursor: self.cursor,
                keys: &keys,
            };
            match (self.screen.browse(&view)?, self.focus) {
                (BrowseAction::Quit, _) => return Ok(BrowseExit::Quit),
                (BrowseAction::Config, _) => {
                    self.session.edit_config(self.screen)?;
                    return Ok(BrowseExit::Restart);
                }
                (BrowseAction::Focus { entry, cursor }, _) => {
                    self.focus = Some(entry);
                    self.cursor = cursor;
                }
                (BrowseAction::Enter, Some(index)) => self.activate(index),
                (BrowseAction::Command(name), Some(index)) => {
                    self.run_command(index, name)
                }
                (BrowseAction::Enter | BrowseAction::Command(_), None) => {}
            }
        }
    }

    fn tiles(entries: &[PluginEntry]) -> Vec<DashboardTile> {
        entries
            .iter()
            .enumerate()
            .filter_map(|(entry, plugin)| {
                Some(DashboardTile {
                    entry,
                    widget: plugin.panel()?,
                })
            })
            .collect()
    }

    /// Enter on a plugin's tile continues its waiting scheduled run,
    /// or else activates the row under the cursor. Failures land on
    /// the entry and show on its tile.
    fn activate(&mut self, index: usize) {
        let entrypoint = match self.session.entries()[index].state() {
            PluginState::Waiting => Entrypoint::Run,
            _ => Entrypoint::Activate {
                item: self.focused_value(index),
            },
        };
        _ = self.session.launch(index, entrypoint, self.screen);
        self.session.refresh_widgets();
    }

    /// A bound key runs its command with the focused row's value as
    /// the first argument, as `gnosis -- <plugin> <command> <value>`.
    fn run_command(&mut self, index: usize, name: String) {
        let args = self.focused_value(index).into_iter().collect();
        let entrypoint = Entrypoint::Command { name, args };
        _ = self.session.launch(index, entrypoint, self.screen);
        self.session.refresh_widgets();
    }

    fn focused_value(&self, index: usize) -> Option<String> {
        let widget = self.session.entries()[index].panel()?;
        let row = widget.entries().get(self.cursor)?;
        Some(row.value().to_string())
    }
}
