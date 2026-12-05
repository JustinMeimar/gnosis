use crate::editor::Editor;
use crate::session::{Conversation, UserReply};
use crate::tui::dashboard::{self, Direction};
use crate::tui::tile::DashboardTile;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::crossterm::{execute, terminal};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{
    Block, List, ListItem, ListState, Paragraph, StatefulWidget, Widget as _,
    Wrap,
};
use ratatui::{DefaultTerminal, Frame};
use std::f64::consts::TAU;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(80);
const PULSE_MILLIS: u128 = 1600;
const LIST_WIDTH: u16 = 28;
const FOCUS: Color = Color::Rgb(255, 215, 60);

#[derive(Clone, Copy, PartialEq)]
pub enum FocusedPane {
    Plugins,
    Dashboard,
}

pub enum BrowseAction {
    Select(usize),
    SwitchPane,
    Enter,
    Settings,
    Config,
    Quit,
}

pub struct PluginRow<'a> {
    pub name: &'a str,
    pub waiting: bool,
    pub broken: bool,
}

/// Everything the browse screen shows. `selected` is an entry
/// index; in the dashboard pane it is the focused tile's entry.
pub struct BrowseView<'a> {
    pub rows: &'a [PluginRow<'a>],
    pub tiles: &'a [DashboardTile],
    pub selected: usize,
    pub pane: FocusedPane,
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
        let last = self.rows.len().saturating_sub(1);
        let target = match (self.pane, code) {
            (_, KeyCode::Tab) => return Some(BrowseAction::SwitchPane),
            (_, KeyCode::Enter) => return Some(BrowseAction::Enter),
            (_, KeyCode::Char('e')) => return Some(BrowseAction::Settings),
            (_, KeyCode::Char('c')) => return Some(BrowseAction::Config),
            (_, KeyCode::Char('q') | KeyCode::Esc) => {
                return Some(BrowseAction::Quit);
            }
            (FocusedPane::Plugins, KeyCode::Up | KeyCode::Char('k')) => {
                self.selected.saturating_sub(1)
            }
            (FocusedPane::Plugins, KeyCode::Down | KeyCode::Char('j')) => {
                (self.selected + 1).min(last)
            }
            (FocusedPane::Dashboard, code) => {
                let from = self.focused_tile()?;
                let tile = dashboard::neighbor(placed, from, direction(code)?)?;
                self.tiles[tile].entry
            }
            _ => return None,
        };
        (target != self.selected).then_some(BrowseAction::Select(target))
    }

    fn focused_tile(&self) -> Option<usize> {
        self.tiles
            .iter()
            .position(|tile| tile.entry == self.selected)
    }

    fn render(&self, frame: &mut Frame, glow: Color) -> Vec<Rect> {
        let [body, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)])
                .areas(frame.area());
        let [list, side] = Layout::horizontal([
            Constraint::Length(LIST_WIDTH),
            Constraint::Fill(1),
        ])
        .areas(body);
        let buf = frame.buffer_mut();
        self.render_plugin_list(list, buf, glow);
        let placed = self.render_dashboard(side, buf);
        let hints = match self.pane {
            FocusedPane::Plugins => "tab dashboard · jk select · enter run",
            FocusedPane::Dashboard => {
                "tab plugins · hjkl move · enter activate"
            }
        };
        Paragraph::new(format!(
            "gnosis · {hints} · e settings · c config · q quit"
        ))
        .render(footer, buf);
        placed
    }

    fn render_plugin_list(&self, area: Rect, buf: &mut Buffer, glow: Color) {
        let items = self.rows.iter().map(|row| {
            let (mark, style) = match (row.broken, row.waiting) {
                (true, _) => ("✗ ", Style::new().fg(Color::Red)),
                (false, true) => ("● ", Style::new().fg(glow)),
                (false, false) => ("  ", Style::new()),
            };
            ListItem::new(format!("{mark}{}", row.name)).style(style)
        });
        let (border, highlight) = match self.pane {
            FocusedPane::Plugins => (
                Style::new().fg(FOCUS),
                Style::new().add_modifier(Modifier::REVERSED),
            ),
            FocusedPane::Dashboard => {
                (Style::new(), Style::new().add_modifier(Modifier::BOLD))
            }
        };
        let list = List::new(items)
            .block(Block::bordered().border_style(border).title("plugins"))
            .highlight_style(highlight);
        let mut state = ListState::default().with_selected(Some(self.selected));
        StatefulWidget::render(list, area, buf, &mut state);
    }

    fn render_dashboard(&self, area: Rect, buf: &mut Buffer) -> Vec<Rect> {
        let sizes: Vec<_> =
            self.tiles.iter().map(DashboardTile::size).collect();
        let placed = dashboard::arrange(&sizes, area);
        for (tile, rect) in self.tiles.iter().zip(&placed) {
            let border = match self.pane == FocusedPane::Dashboard
                && tile.entry == self.selected
            {
                true => Style::new().fg(FOCUS),
                false => Style::new(),
            };
            tile.render(*rect, buf, border);
        }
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
