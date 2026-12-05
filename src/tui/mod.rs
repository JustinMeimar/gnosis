mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::host::Entrypoint;
use crate::session::{PluginEntry, Session};
use crate::widget::{ListEntry, RowMark, Widget, WidgetView};
use screen::{BrowseAction, BrowseView};
use tile::{DashboardTile, TileOwner};

pub enum BrowseExit {
    Quit,
    Restart,
}

/// The interactive front end over a Session: one dashboard of
/// tiles, gnosis's plugin list among them. Editing the global
/// config ends the browse with `Restart` so the caller gathers a
/// fresh session.
pub struct Browser<'a> {
    screen: &'a mut Screen,
    session: Session,
    focus: TileOwner,
    cursor: usize,
}

impl Browser<'_> {
    pub fn new(screen: &mut Screen, session: Session) -> Browser<'_> {
        Browser {
            screen,
            session,
            focus: TileOwner::PluginList,
            cursor: 0,
        }
    }

    pub fn browse(&mut self) -> Fallible<BrowseExit> {
        self.session.start_due()?;
        self.session.refresh_widgets();
        loop {
            let tiles = Self::tiles(self.session.entries());
            if !tiles.iter().any(|tile| tile.owner == self.focus) {
                self.focus = TileOwner::PluginList;
                self.cursor = 0;
            }
            let view = BrowseView {
                tiles: &tiles,
                focus: self.focus,
                cursor: self.cursor,
            };
            match self.screen.browse(&view)? {
                BrowseAction::Quit => return Ok(BrowseExit::Quit),
                BrowseAction::Focus { tile, cursor } => {
                    self.focus = tile;
                    self.cursor = cursor;
                }
                BrowseAction::Enter => match self.focus {
                    TileOwner::PluginList => self.configure()?,
                    TileOwner::Plugin(index) => self.activate(index),
                },
                BrowseAction::Config => {
                    self.session.edit_config(self.screen)?;
                    return Ok(BrowseExit::Restart);
                }
            }
        }
    }

    fn tiles(entries: &[PluginEntry]) -> Vec<DashboardTile> {
        let plugin_list = DashboardTile {
            owner: TileOwner::PluginList,
            widget: Self::plugin_list(entries),
        };
        let widgets =
            entries
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| {
                    Some(DashboardTile {
                        owner: TileOwner::Plugin(index),
                        widget: entry.panel()?,
                    })
                });
        std::iter::once(plugin_list).chain(widgets).collect()
    }

    fn plugin_list(entries: &[PluginEntry]) -> Widget {
        let items = entries
            .iter()
            .map(|entry| ListEntry::Labeled {
                text: entry.name().to_string(),
                value: None,
                mark: match (entry.is_broken(), entry.is_waiting()) {
                    (true, _) => Some(RowMark::Error),
                    (false, true) => Some(RowMark::Attention),
                    (false, false) => None,
                },
            })
            .collect();
        Widget {
            title: "plugins".into(),
            view: WidgetView::List { items },
        }
    }

    fn configure(&mut self) -> Fallible<()> {
        if self.cursor < self.session.entries().len() {
            self.session.edit_settings(self.cursor, self.screen)?;
            self.session.refresh_widgets();
        }
        Ok(())
    }

    /// Enter on a plugin's tile continues its waiting scheduled run,
    /// or else activates the row under the cursor. Failures land on
    /// the entry and show on its tile.
    fn activate(&mut self, index: usize) {
        let entrypoint = match self.session.entries()[index].is_waiting() {
            true => Entrypoint::Run,
            false => Entrypoint::Activate {
                item: self.focused_value(index),
            },
        };
        _ = self.session.launch(index, entrypoint, self.screen);
        self.session.refresh_widgets();
    }

    fn focused_value(&self, index: usize) -> Option<String> {
        let widget = self.session.entries()[index].panel()?;
        let row = widget.entries().get(self.cursor)?;
        Some(row.value().to_string())
    }
}
