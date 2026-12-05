use crate::tui::dashboard::TileSize;
use crate::widget::{ListEntry, RowMark, Widget, WidgetView};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Gauge, List, ListItem, ListState, Paragraph, Sparkline,
    StatefulWidget, Widget as _, Wrap,
};

const BORDER: usize = 2;
const MARK_WIDTH: usize = 2;
const MIN_WIDTH: usize = 16;
const TEXT_WIDTH: usize = 60;
const GAUGE_WIDTH: usize = 30;
const SHADES: [Color; 5] = [
    Color::DarkGray,
    Color::Rgb(14, 68, 41),
    Color::Rgb(0, 109, 50),
    Color::Rgb(38, 166, 65),
    Color::Rgb(57, 211, 83),
];

/// Where a tile comes from: gnosis's own plugin list, or the
/// widget of the plugin entry at this index.
#[derive(Clone, Copy, PartialEq)]
pub enum TileOwner {
    PluginList,
    Plugin(usize),
}

pub struct DashboardTile {
    pub owner: TileOwner,
    pub widget: Widget,
}

/// How a tile is drawn this frame: its border, the highlighted list
/// row when focused, and the current pulse for attention marks.
pub struct TileLook {
    pub border: Style,
    pub cursor: Option<usize>,
    pub glow: Color,
}

impl DashboardTile {
    /// The cells needed to show all of the widget, text wrapped at
    /// TEXT_WIDTH.
    pub fn size(&self) -> TileSize {
        let widest = |lines: &mut dyn Iterator<Item = &str>| {
            lines
                .map(|line| Line::from(line).width())
                .max()
                .unwrap_or(0)
        };
        let (width, height) = match &self.widget.view {
            WidgetView::Text { body } => {
                let width = widest(&mut body.lines()).min(TEXT_WIDTH);
                let height = Paragraph::new(body.as_str())
                    .wrap(Wrap { trim: false })
                    .line_count(fit(width));
                (width, height)
            }
            WidgetView::List { items } => {
                let marks = match items.iter().any(|item| item.mark().is_some())
                {
                    true => MARK_WIDTH,
                    false => 0,
                };
                (
                    widest(&mut items.iter().map(ListEntry::text)) + marks,
                    items.len(),
                )
            }
            WidgetView::Grid { rows } => {
                (rows.iter().map(Vec::len).max().unwrap_or(0) * 2, rows.len())
            }
            WidgetView::Sparkline { values } => (values.len(), 4),
            WidgetView::Gauge { .. } => (GAUGE_WIDTH, 1),
        };
        let title = Line::from(self.widget.title.as_str()).width();
        TileSize {
            width: fit(width.max(title).max(MIN_WIDTH) + BORDER),
            height: fit(height + BORDER),
        }
    }

    pub fn render(&self, area: Rect, buf: &mut Buffer, look: &TileLook) {
        let block = Block::bordered()
            .border_style(look.border)
            .title(self.widget.title.as_str());
        match &self.widget.view {
            WidgetView::Text { body } => Paragraph::new(body.as_str())
                .wrap(Wrap { trim: false })
                .block(block)
                .render(area, buf),
            WidgetView::List { items } => {
                let list = List::new(list_items(items, look.glow))
                    .block(block)
                    .highlight_style(
                        Style::new().add_modifier(Modifier::REVERSED),
                    );
                let mut state = ListState::default().with_selected(look.cursor);
                StatefulWidget::render(list, area, buf, &mut state);
            }
            WidgetView::Grid { rows } => Paragraph::new(grid_lines(rows))
                .block(block)
                .render(area, buf),
            WidgetView::Sparkline { values } => Sparkline::default()
                .data(values.iter().copied())
                .block(block)
                .render(area, buf),
            WidgetView::Gauge { ratio, label } => {
                let gauge = Gauge::default()
                    .ratio(ratio.clamp(0.0, 1.0))
                    .block(block);
                match label {
                    Some(label) => {
                        gauge.label(label.as_str()).render(area, buf)
                    }
                    None => gauge.render(area, buf),
                }
            }
        }
    }
}

/// Marked rows get a symbol and color; when any row is marked the
/// rest are indented to line up.
fn list_items(items: &[ListEntry], glow: Color) -> Vec<ListItem<'_>> {
    let marked = items.iter().any(|item| item.mark().is_some());
    items
        .iter()
        .map(|item| {
            let (symbol, style) = match item.mark() {
                Some(RowMark::Attention) => ("● ", Style::new().fg(glow)),
                Some(RowMark::Error) => ("✗ ", Style::new().fg(Color::Red)),
                None if marked => ("  ", Style::new()),
                None => ("", Style::new()),
            };
            ListItem::new(format!("{symbol}{}", item.text())).style(style)
        })
        .collect()
}

fn fit(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}

fn grid_lines(rows: &[Vec<f64>]) -> Vec<Line<'static>> {
    rows.iter()
        .map(|row| {
            Line::from(
                row.iter()
                    .map(|&value| grid_cell(value))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

fn grid_cell(value: f64) -> Span<'static> {
    if value < 0.0 {
        return Span::raw("  ");
    }
    let shade = (value.min(1.0) * 4.0).ceil() as usize;
    Span::styled("■ ", Style::new().fg(SHADES[shade]))
}
