mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::plugin::{Entrypoint, PluginState};
use crate::session::{PluginEntry, Session};
use screen::{BrowseAction, BrowseView};
use tile::DashboardTile;

pub enum BrowseExit {
    Quit,
    Restart,
}

pub fn browse(
    screen: &mut Screen,
    mut session: Session,
) -> Fallible<BrowseExit> {
    let mut focus = None;
    let mut cursor = 0;
    session.start_due(screen)?;
    session.refresh_widgets();
    loop {
        let tiles = dashboard_tiles(session.entries());
        if !tiles.iter().any(|tile| Some(tile.entry) == focus) {
            focus = tiles.first().map(|tile| tile.entry);
            cursor = 0;
        }
        let keys = match focus {
            Some(index) => session.entries()[index].key_bindings(),
            None => Vec::new(),
        };
        let view = BrowseView {
            tiles: &tiles,
            focus,
            cursor,
            keys: &keys,
        };
        let (index, entrypoint) = match (screen.browse(&view)?, focus) {
            (BrowseAction::Quit, _) => return Ok(BrowseExit::Quit),
            (BrowseAction::Config, _) => {
                session.edit_config(screen)?;
                return Ok(BrowseExit::Restart);
            }
            (
                BrowseAction::Focus {
                    entry,
                    cursor: selected,
                },
                _,
            ) => {
                focus = Some(entry);
                cursor = selected;
                continue;
            }
            (BrowseAction::Enter, Some(index)) => {
                let entrypoint = if matches!(
                    session.entries()[index].state(),
                    PluginState::Waiting
                ) {
                    Entrypoint::Run
                } else {
                    Entrypoint::Activate {
                        item: focused_value(&session.entries()[index], cursor),
                    }
                };
                (index, entrypoint)
            }
            (BrowseAction::Command(name), Some(index)) => (
                index,
                Entrypoint::Command {
                    name,
                    args: focused_value(&session.entries()[index], cursor)
                        .into_iter()
                        .collect(),
                },
            ),
            (_, None) => continue,
        };
        _ = session.launch(index, entrypoint, screen);
        session.refresh_widgets();
    }
}

fn dashboard_tiles(entries: &[PluginEntry]) -> Vec<DashboardTile<'_>> {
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

fn focused_value(entry: &PluginEntry, cursor: usize) -> Option<String> {
    let widget = entry.panel()?;
    widget.values().nth(cursor).map(String::from)
}
