use crate::editor::Editor;
use crate::host::RESERVED_KEYS;
use crate::session::{Conversation, UserReply};
use crate::tui::dashboard::{self, Direction};
use crate::tui::tile::{DashboardTile, TileLook};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::crossterm::{execute, terminal};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{
    Block, List, ListState, Paragraph, StatefulWidget, Widget as _, Wrap,
};
use ratatui::{DefaultTerminal, Frame};
use std::f64::consts::TAU;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(80);
const PULSE_MILLIS: u128 = 1600;
const FOCUS: Color = Color::Rgb(255, 215, 60);

pub enum BrowseAction {
    Focus { entry: usize, cursor: usize },
    Enter,
    Command(String),
    Config,
    Quit,
}

/// Everything the browse screen shows: the tiles, which one has
/// focus, the row `cursor` within it, and the keys its plugin binds.
pub struct BrowseView<'a> {
    pub tiles: &'a [DashboardTile],
    pub focus: Option<usize>,
    pub cursor: usize,
    pub keys: &'a [(char, String)],
}

pub struct Screen {
    terminal: DefaultTerminal,
    editor: Editor,
}

impl Conversation for Screen {
    fn ask(&mut self, title: &str, question: &str) -> io::Result<UserReply> {
        let mut input = String::new();
        loop {
            self.terminal.draw(|frame| {
                Paragraph::new(format!("{question}\n\n> {input}█"))
                    .wrap(Wrap { trim: false })
                    .block(
                        Block::bordered()
                            .title(title)
                            .title_bottom("enter answer · esc abort"),
                    )
                    .render(frame.area(), frame.buffer_mut())
            })?;
            match Self::next_key()?.code {
                KeyCode::Enter => return Ok(UserReply::Answer(input)),
                KeyCode::Esc => return Ok(UserReply::Abort),
                KeyCode::Backspace => _ = input.pop(),
                KeyCode::Char(c) => input.push(c),
                _ => {}
            }
        }
    }

    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<UserReply> {
        let mut selected = 0;
        loop {
            self.terminal.draw(|frame| {
                let list = List::new(options.iter().map(String::as_str))
                    .block(
                        Block::bordered()
                            .title(format!("{title} · {prompt}"))
                            .title_bottom(
                                "jk select · enter choose · esc abort",
                            ),
                    )
                    .highlight_style(
                        Style::new().add_modifier(Modifier::REVERSED),
                    );
                let mut state =
                    ListState::default().with_selected(Some(selected));
                StatefulWidget::render(
                    list,
                    frame.area(),
                    frame.buffer_mut(),
                    &mut state,
                );
            })?;
            match Self::next_key()?.code {
                KeyCode::Enter => {
                    return Ok(UserReply::Answer(options[selected].clone()));
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    return Ok(UserReply::Abort);
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1).min(options.len() - 1)
                }
                _ => {}
            }
        }
    }

    fn edit(&mut self, path: &Path) -> io::Result<()> {
        ratatui::restore();
        let opened = self.editor.open(path);
        terminal::enable_raw_mode()?;
        execute!(io::stdout(), terminal::EnterAlternateScreen)?;
        self.terminal.clear()?;
        opened
    }
}

impl Screen {
    pub fn new(terminal: DefaultTerminal, editor: Editor) -> Screen {
        Screen { terminal, editor }
    }

    pub fn browse(&mut self, view: &BrowseView) -> io::Result<BrowseAction> {
        let started = Instant::now();
        loop {
            let glow = glow(started.elapsed());
            let mut placed = Vec::new();
            self.terminal
                .draw(|frame| placed = view.render(frame, glow))?;
            if !event::poll(FRAME)? {
                continue;
            }
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
                && let Some(action) = view.action(key.code, &placed)
            {
                return Ok(action);
            }
        }
    }

    fn next_key() -> io::Result<KeyEvent> {
        loop {
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                return Ok(key);
            }
        }
    }
}

fn glow(elapsed: Duration) -> Color {
    let phase =
        (elapsed.as_millis() % PULSE_MILLIS) as f64 / PULSE_MILLIS as f64;
    let level = 0.5 - 0.5 * (phase * TAU).cos();
    let mix = |dim: f64, bright: f64| (dim + (bright - dim) * level) as u8;
    Color::Rgb(mix(110.0, 255.0), mix(80.0, 215.0), mix(20.0, 60.0))
}

impl BrowseView<'_> {
    fn action(&self, code: KeyCode, placed: &[Rect]) -> Option<BrowseAction> {
        match code {
            KeyCode::Enter => Some(BrowseAction::Enter),
            KeyCode::Char('c') => Some(BrowseAction::Config),
            KeyCode::Char('q') | KeyCode::Esc => Some(BrowseAction::Quit),
            KeyCode::Char(pressed) if !RESERVED_KEYS.contains(pressed) => {
                let (_, command) =
                    self.keys.iter().find(|(key, _)| *key == pressed)?;
                Some(BrowseAction::Command(command.clone()))
            }
            code => {
                let (entry, cursor) =
                    self.focus_move(direction(code)?, placed)?;
                Some(BrowseAction::Focus { entry, cursor })
            }
        }
    }

    /// Up and down walk the focused list's rows first and cross to
    /// the next tile at its edge, landing on the row nearest the
    /// edge crossed.
    fn focus_move(
        &self,
        toward: Direction,
        placed: &[Rect],
    ) -> Option<(usize, usize)> {
        let from = self
            .tiles
            .iter()
            .position(|tile| Some(tile.entry) == self.focus)?;
        let rows = self.tiles[from].widget.entries().len();
        match toward {
            Direction::Down if self.cursor + 1 < rows => {
                return Some((self.tiles[from].entry, self.cursor + 1));
            }
            Direction::Up if self.cursor > 0 => {
                return Some((self.tiles[from].entry, self.cursor - 1));
            }
            _ => {}
        }
        let tile = &self.tiles[dashboard::neighbor(placed, from, toward)?];
        let cursor = match toward {
            Direction::Up => tile.widget.entries().len().saturating_sub(1),
            _ => 0,
        };
        Some((tile.entry, cursor))
    }

    fn render(&self, frame: &mut Frame, glow: Color) -> Vec<Rect> {
        let [body, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)])
                .areas(frame.area());
        let buf = frame.buffer_mut();
        let sizes: Vec<_> =
            self.tiles.iter().map(DashboardTile::size).collect();
        let placed = dashboard::arrange(&sizes, body);
        for (tile, rect) in self.tiles.iter().zip(&placed) {
            let look = match Some(tile.entry) == self.focus {
                true => TileLook {
                    border: Style::new().fg(FOCUS),
                    cursor: Some(self.cursor),
                    glow,
                },
                false => TileLook {
                    border: Style::new(),
                    cursor: None,
                    glow,
                },
            };
            tile.render(*rect, buf, &look);
        }
        let bound = self
            .keys
            .iter()
            .map(|(key, command)| format!(" · {key} {command}"));
        Paragraph::new(format!(
            "gnosis · hjkl move · enter select{} · c config · q quit",
            bound.collect::<String>()
        ))
        .render(footer, buf);
        placed
    }
}

fn direction(code: KeyCode) -> Option<Direction> {
    match code {
        KeyCode::Left | KeyCode::Char('h') => Some(Direction::Left),
        KeyCode::Down | KeyCode::Char('j') => Some(Direction::Down),
        KeyCode::Up | KeyCode::Char('k') => Some(Direction::Up),
        KeyCode::Right | KeyCode::Char('l') => Some(Direction::Right),
        _ => None,
    }
}
