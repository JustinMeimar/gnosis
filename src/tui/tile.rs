use crate::tui::dashboard::TileSize;
use crate::widget::{SpanStyle, Widget, WidgetLine, WidgetSpan};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget as _};

const BORDER: u16 = 1;
const MIN_WIDTH: usize = 16;
const SHADES: [Color; 5] = [
    Color::DarkGray,
    Color::Rgb(14, 68, 41),
    Color::Rgb(0, 109, 50),
    Color::Rgb(38, 166, 65),
    Color::Rgb(57, 211, 83),
];

/// The widget of the plugin entry at index `entry`.
pub struct DashboardTile<'a> {
    pub entry: usize,
    pub hotkey: Option<char>,
    pub widget: &'a Widget,
}

impl DashboardTile<'_> {
    fn title(&self) -> String {
        match self.hotkey {
            Some(key) => format!("[{key}] {}", self.widget.title),
            None => self.widget.title.clone(),
        }
    }

    /// The cells needed to show every line unwrapped, up to the
    /// widget's height.
    pub fn size(&self) -> TileSize {
        let widest = self
            .widget
            .lines
            .iter()
            .map(line_width)
            .max()
            .unwrap_or(0);
        let title = Line::from(self.title()).width();
        TileSize {
            width: fit(widest.max(title).max(MIN_WIDTH)) + 2 * BORDER,
            height: fit(self.visible_rows()) + 2 * BORDER,
        }
    }

    fn visible_rows(&self) -> usize {
        let rows = self.widget.lines.len();
        self.widget
            .height
            .map_or(rows, |height| rows.min(height))
    }

    /// The rows hidden above: every page before the cursor's.
    pub fn scroll(&self, cursor: Option<usize>) -> u16 {
        fit(self.page(cursor) * self.visible_rows())
    }

    fn page(&self, cursor: Option<usize>) -> usize {
        let mut seen = 0;
        let cursor_row = cursor.and_then(|cursor| {
            self.widget.lines.iter().position(|line| {
                seen += selectable_in(line);
                seen > cursor
            })
        });
        cursor_row.unwrap_or(0) / self.visible_rows().max(1)
    }

    fn pages(&self) -> usize {
        self.widget
            .lines
            .len()
            .div_ceil(self.visible_rows().max(1))
    }

    pub fn render(
        &self,
        area: Rect,
        buf: &mut Buffer,
        focused_cursor: Option<usize>,
        accent: Color,
        glow: Color,
    ) {
        let border = if focused_cursor.is_some() {
            Style::new().fg(accent)
        } else {
            Style::new()
        };
        let mut block = Block::bordered()
            .border_style(border)
            .title(self.title());
        if self.pages() > 1 {
            let page = self.page(focused_cursor) + 1;
            block = block.title_bottom(
                Line::from(format!("{page}/{}", self.pages())).right_aligned(),
            );
        }
        let mut selectable = 0;
        let lines: Vec<Line> = self
            .widget
            .lines
            .iter()
            .map(|line| {
                Line::from_iter(line.spans().iter().map(|span| {
                    let mut style = span_style(span, glow);
                    if span.value().is_some() {
                        if focused_cursor == Some(selectable) {
                            style = style.add_modifier(Modifier::REVERSED);
                        }
                        selectable += 1;
                    }
                    Span::styled(span.text(), style)
                }))
            })
            .collect();
        Paragraph::new(lines)
            .block(block)
            .scroll((self.scroll(focused_cursor), 0))
            .render(area, buf);
    }

    /// Where each selectable span sits when the unscrolled tile fills
    /// `area`, in reading order.
    pub fn targets(&self, area: Rect) -> Vec<Rect> {
        self.placed_spans(area)
            .into_iter()
            .filter(|(span, _)| span.value().is_some())
            .map(|(_, rect)| rect)
            .collect()
    }

    /// The targets on the first page, the one an unfocused tile shows.
    pub fn arrivals(&self, area: Rect) -> Vec<Rect> {
        let bottom = area.y + BORDER + fit(self.visible_rows());
        self.targets(area)
            .into_iter()
            .take_while(|rect| rect.y < bottom)
            .collect()
    }

    /// Each linked span's visible cells once scrolled, with its URL.
    pub fn links(
        &self,
        area: Rect,
        focused_cursor: Option<usize>,
    ) -> Vec<(Rect, &str)> {
        let scroll = self.scroll(focused_cursor);
        let inner = Block::bordered().inner(area);
        self.placed_spans(area)
            .into_iter()
            .filter_map(|(span, rect)| {
                let shown = Rect {
                    y: rect.y.checked_sub(scroll)?,
                    ..rect
                }
                .intersection(inner);
                (!shown.is_empty()).then_some((shown, span.link()?))
            })
            .collect()
    }

    fn placed_spans(&self, area: Rect) -> Vec<(&WidgetSpan, Rect)> {
        let mut placed = Vec::new();
        for (row, line) in self.widget.lines.iter().enumerate() {
            let mut column = 0;
            for span in line.spans() {
                let width = fit(Span::raw(span.text()).width());
                placed.push((
                    span,
                    Rect::new(
                        area.x + BORDER + column,
                        area.y + BORDER + fit(row),
                        width,
                        1,
                    ),
                ));
                column += width;
            }
        }
        placed
    }
}

fn selectable_in(line: &WidgetLine) -> usize {
    line.spans()
        .iter()
        .filter(|span| span.value().is_some())
        .count()
}

fn line_width(line: &WidgetLine) -> usize {
    line.spans()
        .iter()
        .map(|span| Span::raw(span.text()).width())
        .sum()
}

fn span_style(span: &WidgetSpan, glow: Color) -> Style {
    let WidgetSpan::Styled {
        style,
        shade: shade_level,
        fg: foreground,
        bg: background,
        ..
    } = span
    else {
        return Style::default();
    };
    let mut style = match style {
        Some(SpanStyle::Attention) => Style::new().fg(glow),
        Some(SpanStyle::Error) => Style::new().fg(Color::Red),
        Some(SpanStyle::Dim) => Style::new().fg(Color::DarkGray),
        None => Style::new(),
    };
    if let Some(level) = shade_level {
        style = style.bg(shade(*level));
    }
    if let Some(color) = foreground
        .as_deref()
        .and_then(|color| color.parse().ok())
    {
        style = style.fg(color);
    }
    if let Some(color) = background
        .as_deref()
        .and_then(|color| color.parse().ok())
    {
        style = style.bg(color);
    }
    style
}

fn shade(level: f64) -> Color {
    SHADES[(level.clamp(0.0, 1.0) * 4.0).ceil() as usize]
}

fn fit(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}
