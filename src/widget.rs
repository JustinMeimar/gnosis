use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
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

    pub fn height(&self) -> Constraint {
        let inner = match &self.view {
            View::Text { .. } => return Constraint::Fill(1),
            View::List { items } => items.len(),
            View::Grid { rows } => rows.len(),
            View::Sparkline { .. } => 4,
            View::Gauge { .. } => 1,
        };
        Constraint::Length(inner as u16 + 2)
    }

    pub fn render(&self, area: Rect, buf: &mut Buffer) {
        let block = Block::bordered().title(self.title.as_str());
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
