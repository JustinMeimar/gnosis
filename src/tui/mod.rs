mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::plugin::Entrypoint;
use crate::session::Session;
use ratatui::style::Color;
use screen::{BrowseAction, BrowseView};
use serde::{Deserialize, Serialize};
use tile::DashboardTile;

/// The config's `[theme]`: `accent` colors the focused tile and
/// pulses behind attention spans.
#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(default)]
pub struct Theme {
    pub accent: Color,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            accent: Color::Rgb(255, 215, 60),
        }
    }
}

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
    let mut help = false;
    session.start(screen);
    let mut widgets = session.widgets();
    loop {
        let tiles: Vec<DashboardTile> = widgets
            .iter()
            .map(|(entry, widget)| DashboardTile {
                entry: *entry,
                widget,
            })
            .collect();
        match tiles.iter().find(|tile| Some(tile.entry) == focus) {
            Some(tile) => {
                let last = tile.widget.values().count().saturating_sub(1);
                cursor = cursor.min(last);
            }
            None => {
                focus = tiles.first().map(|tile| tile.entry);
                cursor = 0;
            }
        }
        let keys = match focus {
            Some(index) => session.key_bindings(index),
            None => Vec::new(),
        };
        let focused_value = tiles
            .iter()
            .find(|tile| Some(tile.entry) == focus)
            .and_then(|tile| tile.widget.values().nth(cursor))
            .map(String::from);
        let view = BrowseView {
            tiles: &tiles,
            focus,
            cursor,
            keys: &keys,
            theme: session.theme,
            help,
        };
        let (index, entrypoint) = match (screen.browse(&view)?, focus) {
            (BrowseAction::Quit, _) => return Ok(BrowseExit::Quit),
            (BrowseAction::Help, _) => {
                help = !help;
                continue;
            }
            (BrowseAction::Config, _) => {
                session.edit_config(screen)?;
                return Ok(BrowseExit::Restart);
            }
            (BrowseAction::Settings, Some(index)) => {
                session.edit_settings(index, screen)?;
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
            (BrowseAction::Enter, Some(index)) => (
                index,
                Entrypoint::Activate {
                    item: focused_value,
                },
            ),
            (BrowseAction::Command(name), Some(index)) => (
                index,
                Entrypoint::Command {
                    name,
                    args: focused_value.into_iter().collect(),
                },
            ),
            (_, None) => continue,
        };
        _ = session.launch(index, entrypoint, screen);
        widgets = session.widgets();
    }
}
