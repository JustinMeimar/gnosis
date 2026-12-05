use crate::app::{Conversation, Reply};
use crate::editor::Editor;
use crate::widget::Widget;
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

pub enum Action {
    Up,
    Down,
    Enter,
    Settings,
    Config,
    Quit,
}

pub struct Row<'a> {
    pub name: &'a str,
    pub due: bool,
    pub broken: bool,
}

pub struct Screen {
    terminal: DefaultTerminal,
    editor: Editor,
}

impl Conversation for Screen {
    fn ask(&mut self, title: &str, question: &str) -> io::Result<Reply> {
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
                KeyCode::Enter => return Ok(Reply::Answer(input)),
                KeyCode::Esc => return Ok(Reply::Abort),
                KeyCode::Backspace => _ = input.pop(),
                KeyCode::Char(c) => input.push(c),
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

    pub fn browse(
        &mut self,
        rows: &[Row],
        selected: usize,
        panel: Option<&Widget>,
    ) -> io::Result<Action> {
        let started = Instant::now();
        loop {
            let overview = Overview {
                rows,
                selected,
                panel,
                glow: Overview::glow(started.elapsed()),
            };
            self.terminal.draw(|frame| overview.render(frame))?;
            if !event::poll(FRAME)? {
                continue;
            }
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => return Ok(Action::Up),
                    KeyCode::Down | KeyCode::Char('j') => {
                        return Ok(Action::Down);
                    }
                    KeyCode::Enter => return Ok(Action::Enter),
                    KeyCode::Char('e') => return Ok(Action::Settings),
                    KeyCode::Char('c') => return Ok(Action::Config),
                    KeyCode::Char('q') | KeyCode::Esc => {
                        return Ok(Action::Quit);
                    }
                    _ => {}
                }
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

struct Overview<'a> {
    rows: &'a [Row<'a>],
    selected: usize,
    panel: Option<&'a Widget>,
    glow: Color,
}

impl Overview<'_> {
    fn glow(elapsed: Duration) -> Color {
        let phase =
            (elapsed.as_millis() % PULSE_MILLIS) as f64 / PULSE_MILLIS as f64;
        let level = 0.5 - 0.5 * (phase * TAU).cos();
        let mix = |dim: f64, bright: f64| (dim + (bright - dim) * level) as u8;
        Color::Rgb(mix(110.0, 255.0), mix(80.0, 215.0), mix(20.0, 60.0))
    }

    fn render(&self, frame: &mut Frame) {
        let [body, footer] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)])
                .areas(frame.area());
        let [list, side] = Layout::horizontal([
            Constraint::Length(LIST_WIDTH),
            Constraint::Fill(1),
        ])
        .areas(body);
        let buf = frame.buffer_mut();
        self.render_plugin_list(list, buf);
        if let Some(widget) = self.panel {
            let [area] = Layout::vertical([widget.height()]).areas(side);
            widget.render(area, buf);
        }
        Paragraph::new(
            "gnosis · ↑↓ select · enter run · e settings · c config · q quit",
        )
        .render(footer, buf);
    }

    fn render_plugin_list(&self, area: Rect, buf: &mut Buffer) {
        let items = self.rows.iter().map(|row| {
            let (mark, style) = match (row.broken, row.due) {
                (true, _) => ("✗ ", Style::new().fg(Color::Red)),
                (false, true) => ("● ", Style::new().fg(self.glow)),
                (false, false) => ("  ", Style::new()),
            };
            ListItem::new(format!("{mark}{}", row.name)).style(style)
        });
        let list = List::new(items)
            .block(Block::bordered().title("plugins"))
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut state = ListState::default().with_selected(Some(self.selected));
        StatefulWidget::render(list, area, buf, &mut state);
    }
}
