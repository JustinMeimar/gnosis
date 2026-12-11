mod dashboard;
mod screen;
mod tile;

pub use screen::Screen;

use crate::Fallible;
use crate::plugin::{Entrypoint, KeyBinding};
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
    let mut state = session.state();
    loop {
        let tiles: Vec<DashboardTile> = state
            .plugins
            .iter()
            .enumerate()
            .filter_map(|(entry, plugin)| {
                let widget = plugin.widget.as_ref()?;
                Some(DashboardTile {
                    entry,
                    hotkey: plugin.hotkey,
                    widget,
                })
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
        let focused = focus.map(|index| &state.plugins[index]);
        let keys: Vec<(char, KeyBinding)> = focused
            .iter()
            .flat_map(|plugin| plugin.keys.clone())
            .filter(|(_, binding)| !binding.global)
            .collect();
        let globals: Vec<(char, usize, KeyBinding)> = state
            .plugins
            .iter()
            .enumerate()
            .flat_map(|(entry, plugin)| {
                plugin
                    .keys
                    .iter()
                    .filter(|(_, binding)| binding.global)
                    .map(move |(key, binding)| (*key, entry, binding.clone()))
            })
            .collect();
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
            globals: &globals,
            theme: state.theme,
            help,
        };
        let (plugin, entrypoint) = match (screen.browse(&view)?, focused) {
            (BrowseAction::Quit, _) => return Ok(BrowseExit::Quit),
            (BrowseAction::Help, _) => {
                help = !help;
                continue;
            }
            (BrowseAction::Config, _) => {
                session.config(screen)?;
                return Ok(BrowseExit::Restart);
            }
            (BrowseAction::Settings, Some(plugin)) => {
                session.settings(&plugin.name, screen)?;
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
            (BrowseAction::Refresh, _) => {
                state = session.state();
                continue;
            }
            (BrowseAction::Enter, Some(plugin)) => (
                plugin.name.clone(),
                Entrypoint::Activate {
                    item: focused_value,
                },
            ),
            (BrowseAction::Command(name), Some(plugin)) => (
                plugin.name.clone(),
                Entrypoint::Command {
                    name,
                    args: focused_value.into_iter().collect(),
                },
            ),
            (BrowseAction::Global { entry, command }, _) => (
                state.plugins[entry].name.clone(),
                Entrypoint::Command {
                    name: command,
                    args: Vec::new(),
                },
            ),
            (_, None) => continue,
        };
        _ = session.launch(&plugin, entrypoint, screen);
        state = session.state();
    }
}
