use crate::tui::dashboard::TileSize;
use crate::widget::{Widget, WidgetView};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Gauge, List, Paragraph, Sparkline, Widget as _, Wrap,
};

const BORDER: usize = 2;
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

/// A widget placed on the dashboard, and the index of the plugin
/// entry it belongs to.
pub struct DashboardTile {
    pub entry: usize,
    pub widget: Widget,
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
                (widest(&mut items.iter().map(String::as_str)), items.len())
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

    pub fn render(&self, area: Rect, buf: &mut Buffer, border: Style) {
        let block = Block::bordered()
            .border_style(border)
            .title(self.widget.title.as_str());
        match &self.widget.view {
            WidgetView::Text { body } => Paragraph::new(body.as_str())
                .wrap(Wrap { trim: false })
                .block(block)
                .render(area, buf),
            WidgetView::List { items } => {
                List::new(items.iter().map(String::as_str))
                    .block(block)
                    .render(area, buf)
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
