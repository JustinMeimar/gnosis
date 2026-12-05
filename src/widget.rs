use crate::dashboard::Size;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Gauge, List, Paragraph, Sparkline, Widget as _, Wrap,
};
use serde::Deserialize;
use std::fmt::Display;

#[derive(Deserialize, Clone)]
pub struct Widget {
    #[serde(default)]
    pub title: String,
    #[serde(flatten)]
    pub view: View,
}

#[derive(Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum View {
    Text { body: String },
    List { items: Vec<String> },
    Grid { rows: Vec<Vec<f64>> },
    Sparkline { values: Vec<u64> },
    Gauge { ratio: f64, label: Option<String> },
}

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

impl Widget {
    pub fn error(plugin: &str, error: &dyn Display) -> Widget {
        Widget {
            title: format!("{plugin} ✗"),
            view: View::Text {
                body: error.to_string().replace('\t', "  "),
            },
        }
    }

    pub fn size(&self) -> Size {
        let border = 2;
        let (width, height) = match &self.view {
            View::Text { body } => {
                let width = body
                    .lines()
                    .map(|line| Line::from(line).width())
                    .max()
                    .unwrap_or(0)
                    .min(TEXT_WIDTH)
                    + border;
                let height = Paragraph::new(body.as_str())
                    .wrap(Wrap { trim: false })
                    .line_count(width as u16 - border as u16)
                    + border;
                (width, height)
            }
            View::List { items } => (
                items
                    .iter()
                    .map(|item| Line::from(item.as_str()).width())
                    .max()
                    .unwrap_or(0)
                    + border,
                items.len() + border,
            ),
            View::Grid { rows } => (
                rows.iter().map(Vec::len).max().unwrap_or(0) * 2 + border,
                rows.len() + border,
            ),
            View::Sparkline { values } => (values.len() + border, 4 + border),
            View::Gauge { .. } => (GAUGE_WIDTH, 1 + border),
        };
        let fit = |cells: usize| u16::try_from(cells).unwrap_or(u16::MAX);
        let title = Line::from(self.title.as_str()).width() + border;
        Size {
            width: fit(width.max(title).max(MIN_WIDTH)),
            height: fit(height),
        }
    }

    pub fn render(&self, area: Rect, buf: &mut Buffer, border: Style) {
        let block = Block::bordered()
            .border_style(border)
            .title(self.title.as_str());
        match &self.view {
            View::Text { body } => Paragraph::new(body.as_str())
                .wrap(Wrap { trim: false })
                .block(block)
                .render(area, buf),
            View::List { items } => List::new(items.iter().map(String::as_str))
                .block(block)
                .render(area, buf),
            View::Grid { rows } => Paragraph::new(Self::grid_lines(rows))
                .block(block)
                .render(area, buf),
            View::Sparkline { values } => Sparkline::default()
                .data(values.iter().copied())
                .block(block)
                .render(area, buf),
            View::Gauge { ratio, label } => {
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

    fn grid_lines(rows: &[Vec<f64>]) -> Vec<Line<'static>> {
        rows.iter()
            .map(|row| {
                Line::from(
                    row.iter()
                        .map(|&value| Self::grid_cell(value))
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
}
