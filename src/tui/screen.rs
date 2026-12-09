use crate::environment::{self, Editor};
use crate::plugin::{Prompter, RESERVED_KEYS};
use crate::tui::Theme;
use crate::tui::dashboard::{self, Direction};
use crate::tui::tile::DashboardTile;
use ratatui::backend::Backend;
use ratatui::buffer::{Buffer, Cell};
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
const GLOW_FLOOR: f64 = 0.4;

pub enum BrowseAction {
    Focus { entry: usize, cursor: usize },
    Enter,
    Command(String),
    Settings,
    Config,
    Quit,
}

/// Everything the browse screen shows: the tiles, which one has
/// focus, the row `cursor` within it, and the keys its plugin binds.
pub struct BrowseView<'a> {
    pub tiles: &'a [DashboardTile<'a>],
    pub focus: Option<usize>,
    pub cursor: usize,
    pub keys: &'a [(char, String)],
    pub theme: Theme,
}

pub struct Screen {
    terminal: DefaultTerminal,
    editor: Editor,
}

impl Prompter for Screen {
    fn ask(
        &mut self,
        title: &str,
        question: &str,
    ) -> io::Result<Option<String>> {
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
                KeyCode::Enter => return Ok(Some(input)),
                KeyCode::Esc => return Ok(None),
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
    ) -> io::Result<Option<String>> {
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
                    return Ok(Some(options[selected].clone()));
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    return Ok(None);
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

    fn attach(
        &mut self,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<i32>> {
        ratatui::restore();
        let status = environment::attach(dir, argv);
        terminal::enable_raw_mode()?;
        execute!(io::stdout(), terminal::EnterAlternateScreen)?;
        self.terminal.clear()?;
        status
    }

    fn editor(&self) -> &Editor {
        &self.editor
    }
}

impl Screen {
    pub fn new(terminal: DefaultTerminal, editor: Editor) -> Screen {
        Screen { terminal, editor }
    }

    pub fn browse(&mut self, view: &BrowseView) -> io::Result<BrowseAction> {
        let started = Instant::now();
        loop {
            let glow = glow(started.elapsed(), view.theme.accent);
            let mut placed = Vec::new();
            execute!(io::stdout(), terminal::BeginSynchronizedUpdate)?;
            let frame = self
                .terminal
                .draw(|frame| placed = view.render(frame, glow))?;
            let linked = linked_cells(frame.buffer, &view.links(&placed));
            let backend = self.terminal.backend_mut();
            backend.draw(linked.iter().map(|(x, y, cell)| (*x, *y, cell)))?;
            Backend::flush(backend)?;
            execute!(io::stdout(), terminal::EndSynchronizedUpdate)?;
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

/// The cells under each link, redrawn wrapped in OSC 8 so the
/// terminal makes them clickable. Ratatui's diff would miscount the
/// escape's width, so they are drawn after it.
fn linked_cells(
    buffer: &Buffer,
    links: &[(Rect, &str)],
) -> Vec<(u16, u16, Cell)> {
    let mut linked = Vec::new();
    for (rect, url) in links {
        let mut cells: Vec<_> = rect
            .positions()
            .filter_map(|at| Some((at.x, at.y, buffer.cell(at)?.clone())))
            .collect();
        if let Some((_, _, first)) = cells.first_mut() {
            first.set_symbol(&format!("\x1b]8;;{url}\x07{}", first.symbol()));
        }
        if let Some((_, _, last)) = cells.last_mut() {
            last.set_symbol(&format!("{}\x1b]8;;\x07", last.symbol()));
        }
        linked.extend(cells);
    }
    linked
}

/// The accent pulsing between full and dimmed brightness; colors
/// without RGB components hold steady.
fn glow(elapsed: Duration, accent: Color) -> Color {
    let Color::Rgb(red, green, blue) = accent else {
        return accent;
    };
    let phase =
        (elapsed.as_millis() % PULSE_MILLIS) as f64 / PULSE_MILLIS as f64;
    let level =
        GLOW_FLOOR + (1.0 - GLOW_FLOOR) * (0.5 - 0.5 * (phase * TAU).cos());
    let mix = |channel: u8| (channel as f64 * level) as u8;
    Color::Rgb(mix(red), mix(green), mix(blue))
}

impl BrowseView<'_> {
    fn action(&self, code: KeyCode, placed: &[Rect]) -> Option<BrowseAction> {
        match code {
            KeyCode::Enter => Some(BrowseAction::Enter),
            KeyCode::Char('c') => Some(BrowseAction::Config),
            KeyCode::Char('s') => Some(BrowseAction::Settings),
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

    /// The cursor moves to the nearest selectable span that way in
    /// the focused tile, else crosses to the neighboring tile and
    /// lands on its span nearest the edge crossed.
    fn focus_move(
        &self,
        toward: Direction,
        placed: &[Rect],
    ) -> Option<(usize, usize)> {
        let from = self
            .tiles
            .iter()
            .position(|tile| Some(tile.entry) == self.focus)?;
        let targets = self.tiles[from].targets(*placed.get(from)?);
        if targets.get(self.cursor).is_some()
            && let Some(next) =
                dashboard::neighbor(&targets, self.cursor, toward)
        {
            return Some((self.tiles[from].entry, next));
        }
        let scroll = self.tiles[from].scroll(Some(self.cursor));
        let origin = match targets.get(self.cursor) {
            Some(target) => Rect {
                y: target.y.saturating_sub(scroll),
                ..*target
            },
            None => placed[from],
        };
        let to = dashboard::neighbor(placed, from, toward)?;
        let arrivals = self.tiles[to].targets(placed[to]);
        let cursor = dashboard::landing(&arrivals, origin, toward);
        Some((self.tiles[to].entry, cursor.unwrap_or(0)))
    }

    fn links(&self, placed: &[Rect]) -> Vec<(Rect, &str)> {
        self.tiles
            .iter()
            .zip(placed)
            .flat_map(|(tile, rect)| {
                let focused = Some(tile.entry) == self.focus;
                tile.links(*rect, focused.then_some(self.cursor))
            })
            .collect()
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
            let focused = Some(tile.entry) == self.focus;
            tile.render(
                *rect,
                buf,
                focused.then_some(self.cursor),
                self.theme.accent,
                glow,
            );
        }
        let bound = self
            .keys
            .iter()
            .map(|(key, command)| format!(" · {key} {command}"));
        Paragraph::new(format!(
            "gnosis · hjkl move · enter select{} · s settings · c config · q quit",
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
