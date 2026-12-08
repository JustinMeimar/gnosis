use crate::tui::dashboard::TileSize;
use crate::widget::{SpanStyle, Widget, WidgetLine, WidgetSpan};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget as _};

const BORDER: u16 = 1;
const FOCUS: Color = Color::Rgb(255, 215, 60);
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
    pub widget: &'a Widget,
}

impl DashboardTile<'_> {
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
        let title = Line::from(self.widget.title.as_str()).width();
        TileSize {
            width: fit(widest.max(title).max(MIN_WIDTH)) + 2 * BORDER,
            height: fit(self.visible_rows()) + 2 * BORDER,
        }
    }

    fn visible_rows(&self) -> usize {
        let rows = self.widget.lines.len();
        self.widget.height.map_or(rows, |height| rows.min(height))
    }

    /// The rows hidden above: the cursor's row centered, clamped so
    /// no rows go unused at either end.
    pub fn scroll(&self, cursor: Option<usize>) -> u16 {
        let visible = self.visible_rows();
        let mut seen = 0;
        let cursor_row = cursor.and_then(|cursor| {
            self.widget.lines.iter().position(|line| {
                seen += selectable_in(line);
                seen > cursor
            })
        });
        let wanted = cursor_row.unwrap_or(0).saturating_sub(visible / 2);
        fit(wanted.min(self.widget.lines.len() - visible))
    }

    pub fn render(
        &self,
        area: Rect,
        buf: &mut Buffer,
        focused_cursor: Option<usize>,
        glow: Color,
    ) {
        let border = if focused_cursor.is_some() {
            Style::new().fg(FOCUS)
        } else {
            Style::new()
        };
        let block = Block::bordered()
            .border_style(border)
            .title(self.widget.title.as_str());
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
        let mut targets = Vec::new();
        for (row, line) in self.widget.lines.iter().enumerate() {
            let mut column = 0;
            for span in line.spans() {
                let width = fit(Span::raw(span.text()).width());
                if span.value().is_some() {
                    targets.push(Rect::new(
                        area.x + BORDER + column,
                        area.y + BORDER + fit(row),
                        width,
                        1,
                    ));
                }
                column += width;
            }
        }
        targets
    }
}

fn selectable_in(line: &WidgetLine) -> usize {
    line.spans().iter().filter(|span| span.value().is_some()).count()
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
