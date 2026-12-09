use serde::{Deserialize, Serialize};
use std::fmt::Display;

const ERROR_WIDTH: usize = 60;

/// What a plugin's `widget` function returns: a title and lines of
/// text. Spans carrying a `value` are what the cursor rests on and
/// what `activate` receives; a `link` URL makes a span clickable. Plugins do all layout themselves; a
/// `height` caps the rows shown, scrolling to keep the cursor in view.
#[derive(Serialize, Deserialize)]
pub struct Widget {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lines: Vec<WidgetLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<usize>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum WidgetLine {
    Spans(Vec<WidgetSpan>),
    Single(WidgetSpan),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum WidgetSpan {
    Plain(String),
    Styled {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<SpanStyle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shade: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fg: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bg: Option<String>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum SpanStyle {
    Attention,
    Error,
    Dim,
}

impl WidgetLine {
    pub fn spans(&self) -> &[WidgetSpan] {
        match self {
            WidgetLine::Spans(spans) => spans,
            WidgetLine::Single(span) => std::slice::from_ref(span),
        }
    }
}

impl WidgetSpan {
    pub fn text(&self) -> &str {
        match self {
            WidgetSpan::Plain(text) | WidgetSpan::Styled { text, .. } => text,
        }
    }

    pub fn value(&self) -> Option<&str> {
        match self {
            WidgetSpan::Styled { value, .. } => value.as_deref(),
            WidgetSpan::Plain(_) => None,
        }
    }

    pub fn link(&self) -> Option<&str> {
        match self {
            WidgetSpan::Styled { link, .. } => link.as_deref(),
            WidgetSpan::Plain(_) => None,
        }
    }
}

impl Widget {
    /// The values of the spans a cursor can rest on, in reading order.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.lines
            .iter()
            .flat_map(WidgetLine::spans)
            .filter_map(WidgetSpan::value)
    }

    pub fn error(plugin: &str, error: &dyn Display) -> Widget {
        let text = error.to_string().replace('\t', "  ");
        Widget {
            title: format!("{plugin} ✗"),
            lines: text
                .lines()
                .flat_map(|line| wrap(line, ERROR_WIDTH))
                .map(|line| WidgetLine::Single(WidgetSpan::Plain(line)))
                .collect(),
            height: None,
        }
    }
}

fn wrap(line: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    match chars.is_empty() {
        true => vec![String::new()],
        false => chars.chunks(width).map(String::from_iter).collect(),
    }
}
