use crate::environment;
use crate::plugin::{KeyBinding, Options, Prompter, RESERVED_KEYS};
use crate::tui::Theme;
use crate::tui::dashboard::{self, Direction};
use crate::tui::tile::DashboardTile;
use ratatui::backend::Backend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::{execute, terminal};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Clear, List, ListState, Padding, Paragraph, StatefulWidget,
    Widget as _, Wrap,
};
use ratatui::{DefaultTerminal, Frame};
use std::f64::consts::TAU;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(80);
const REFRESH: Duration = Duration::from_secs(1);
const PULSE_MILLIS: u128 = 1600;
const GLOW_FLOOR: f64 = 0.4;
const HELP_HINT: &str = "any key closes";
const CHOOSE_HINT: &str =
    "type to search · ↑↓ select · enter choose · esc abort";

/// The keys gnosis handles itself, as the footer and help list them.
const GNOSIS_KEYS: [(&str, &str); 7] = [
    ("hjkl", "move"),
    ("1-9", "jump"),
    ("enter", "select"),
    ("s", "settings"),
    ("c", "config"),
    ("?", "help"),
    ("q", "quit"),
];

pub enum BrowseAction {
    Focus { entry: usize, cursor: usize },
    Enter,
    Command(String),
    Global { entry: usize, command: String },
    Settings,
    Config,
    Help,
    Refresh,
    Quit,
}

/// Everything the browse screen shows: the tiles, which one has
/// focus, the row `cursor` within it, the keys its plugin binds, the
/// global keys with their plugin entries, and whether the help modal
/// covers them.
pub struct BrowseView<'a> {
    pub tiles: &'a [DashboardTile<'a>],
    pub focus: Option<usize>,
    pub cursor: usize,
    pub keys: &'a [(char, KeyBinding)],
    pub globals: &'a [(char, usize, KeyBinding)],
    pub theme: Theme,
    pub help: bool,
}

pub struct Screen {
    terminal: DefaultTerminal,
    opened: Instant,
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
        options: &mut Options,
    ) -> io::Result<Option<String>> {
        let mut query = String::new();
        let mut shown = options(&query)?;
        let mut selected = 0;
        loop {
            self.terminal.draw(|frame| {
                let block = Block::bordered()
                    .title(format!("{title} · {prompt}"))
                    .title_bottom(CHOOSE_HINT);
                let [input, list] = Layout::vertical([
                    Constraint::Length(2),
                    Constraint::Min(0),
                ])
                .areas(block.inner(frame.area()));
                block.render(frame.area(), frame.buffer_mut());
                Paragraph::new(format!("> {query}█"))
                    .render(input, frame.buffer_mut());
                let list_widget = List::new(shown.iter().map(String::as_str))
                    .highlight_style(
                        Style::new().add_modifier(Modifier::REVERSED),
                    );
                let mut state =
                    ListState::default().with_selected(Some(selected));
                StatefulWidget::render(
                    list_widget,
                    list,
                    frame.buffer_mut(),
                    &mut state,
                );
            })?;
            let key = Self::next_key()?;
            let control = key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Enter => {
                    if let Some(choice) = shown.get(selected) {
                        return Ok(Some(choice.clone()));
                    }
                }
                KeyCode::Esc => return Ok(None),
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Char('p' | 'k') if control => {
                    selected = selected.saturating_sub(1)
                }
                KeyCode::Down => {
                    selected = (selected + 1).min(shown.len().saturating_sub(1))
                }
                KeyCode::Char('n' | 'j') if control => {
                    selected = (selected + 1).min(shown.len().saturating_sub(1))
                }
                KeyCode::Backspace => {
                    query.pop();
                    shown = options(&query)?;
                    selected = 0;
                }
                KeyCode::Char(c) => {
                    query.push(c);
                    shown = options(&query)?;
                    selected = 0;
                }
                _ => {}
            }
        }
    }

    fn attach(
        &mut self,
        _: &str,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<Option<i32>>> {
        ratatui::restore();
        let status = environment::attach(dir, argv);
        terminal::enable_raw_mode()?;
        execute!(io::stdout(), terminal::EnterAlternateScreen)?;
        self.terminal.clear()?;
        status.map(Some)
    }
}

impl Screen {
    pub fn new(terminal: DefaultTerminal, opened: Instant) -> Screen {
        Screen { terminal, opened }
    }

    pub fn browse(&mut self, view: &BrowseView) -> io::Result<BrowseAction> {
        let started = Instant::now();
        loop {
            let glow = glow(self.opened.elapsed(), view.theme.accent);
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
            if started.elapsed() >= REFRESH && !view.help {
                return Ok(BrowseAction::Refresh);
            }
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
        if self.help {
            return Some(BrowseAction::Help);
        }
        match code {
            KeyCode::Enter => Some(BrowseAction::Enter),
            KeyCode::Char('c') => Some(BrowseAction::Config),
            KeyCode::Char('s') => Some(BrowseAction::Settings),
            KeyCode::Char('?') => Some(BrowseAction::Help),
            KeyCode::Char('q') | KeyCode::Esc => Some(BrowseAction::Quit),
            KeyCode::Char(pressed) if pressed.is_ascii_digit() => {
                let tile = self
                    .tiles
                    .iter()
                    .find(|tile| tile.hotkey == Some(pressed))?;
                Some(BrowseAction::Focus {
                    entry: tile.entry,
                    cursor: 0,
                })
            }
            KeyCode::Char(pressed) if !RESERVED_KEYS.contains(pressed) => {
                if let Some((_, entry, binding)) =
                    self.globals.iter().find(|(key, ..)| *key == pressed)
                {
                    return Some(BrowseAction::Global {
                        entry: *entry,
                        command: binding.command.clone(),
                    });
                }
                let (_, binding) =
                    self.keys.iter().find(|(key, _)| *key == pressed)?;
                Some(BrowseAction::Command(binding.command.clone()))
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
            && let Some(next) = dashboard::step(&targets, self.cursor, toward)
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
        let arrivals = self.tiles[to].arrivals(placed[to]);
        let cursor = dashboard::landing(&arrivals, origin, toward);
        Some((self.tiles[to].entry, cursor.unwrap_or(0)))
    }

    fn links(&self, placed: &[Rect]) -> Vec<(Rect, &str)> {
        if self.help {
            return Vec::new();
        }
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
        Paragraph::new(self.footer()).render(footer, buf);
        if self.help {
            self.render_help(body, buf);
        }
        placed
    }

    /// Gnosis's movement keys, the focused plugin's commands, the
    /// global commands, then gnosis's own commands.
    fn footer(&self) -> String {
        let (movement, commands) = GNOSIS_KEYS.split_at(3);
        let bound = self
            .bindings()
            .map(|(key, binding)| (key.to_string(), binding.command.as_str()));
        let movement = movement
            .iter()
            .map(|(key, desc)| (key.to_string(), *desc));
        let commands = commands
            .iter()
            .map(|(key, desc)| (key.to_string(), *desc));
        movement
            .chain(bound)
            .chain(commands)
            .fold("gnosis".to_string(), |footer, (key, desc)| {
                format!("{footer} · {key} {desc}")
            })
    }

    /// The focused plugin's keys, then the global ones.
    fn bindings(&self) -> impl Iterator<Item = (&char, &KeyBinding)> {
        let globals = self
            .globals
            .iter()
            .map(|(key, _, binding)| (key, binding));
        self.keys
            .iter()
            .map(|(key, binding)| (key, binding))
            .chain(globals)
    }

    /// The plugin keys above gnosis's, centered over `area`.
    fn render_help(&self, area: Rect, buf: &mut Buffer) {
        let plugin = self
            .bindings()
            .map(|(key, binding)| (key.to_string(), binding.desc.as_str()));
        let gnosis = GNOSIS_KEYS
            .iter()
            .map(|(key, desc)| (key.to_string(), *desc));
        let mut rows: Vec<(String, &str)> = plugin.collect();
        if !rows.is_empty() {
            rows.push((String::new(), ""));
        }
        rows.extend(gnosis);
        let key_width = rows
            .iter()
            .map(|(key, _)| key.len())
            .max()
            .unwrap_or(0);
        let lines: Vec<Line> = rows
            .iter()
            .map(|(key, desc)| {
                Line::from(vec![
                    Span::styled(
                        format!("{key:<key_width$}  "),
                        Style::new().fg(self.theme.accent),
                    ),
                    Span::raw(*desc),
                ])
            })
            .collect();
        let title = self
            .tiles
            .iter()
            .find(|tile| Some(tile.entry) == self.focus)
            .map_or("gnosis", |tile| tile.widget.title.as_str());
        let width = lines
            .iter()
            .map(Line::width)
            .max()
            .unwrap_or(0)
            .max(title.len())
            .max(HELP_HINT.len());
        let [modal] = Layout::horizontal([Constraint::Length(fit(width) + 4)])
            .flex(Flex::Center)
            .areas(area);
        let [modal] =
            Layout::vertical([Constraint::Length(fit(lines.len()) + 2)])
                .flex(Flex::Center)
                .areas(modal);
        Clear.render(modal, buf);
        Paragraph::new(lines)
            .block(
                Block::bordered()
                    .border_style(Style::new().fg(self.theme.accent))
                    .title(title)
                    .title_bottom(HELP_HINT)
                    .padding(Padding::horizontal(1)),
            )
            .render(modal, buf);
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

fn fit(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}
