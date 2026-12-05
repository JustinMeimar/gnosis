use serde::{Deserialize, Serialize};
use std::fmt::Display;

/// What a plugin's `widget` function returns: a title and one of
/// a few display kinds. Front ends decide how to draw it.
#[derive(Serialize, Deserialize, Clone)]
pub struct Widget {
    #[serde(default)]
    pub title: String,
    #[serde(flatten)]
    pub view: WidgetView,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum WidgetView {
    Text { body: String },
    List { items: Vec<ListEntry> },
    Grid { rows: Vec<Vec<f64>> },
    Sparkline { values: Vec<u64> },
    Gauge { ratio: f64, label: Option<String> },
}

/// A row of a list widget: plain text, or a table whose `value`
/// (default: the text) is what `activate` receives when the row is
/// chosen, with an optional mark drawn before it.
#[derive(Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum ListEntry {
    Plain(String),
    Labeled {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<RowMark>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum RowMark {
    Attention,
    Error,
}

impl ListEntry {
    pub fn text(&self) -> &str {
        match self {
            ListEntry::Plain(text) | ListEntry::Labeled { text, .. } => text,
        }
    }

    pub fn value(&self) -> &str {
        match self {
            ListEntry::Labeled {
                value: Some(value), ..
            } => value,
            _ => self.text(),
        }
    }

    pub fn mark(&self) -> Option<RowMark> {
        match self {
            ListEntry::Labeled { mark, .. } => *mark,
            ListEntry::Plain(_) => None,
        }
    }
}

impl Widget {
    /// The rows a cursor can rest on; empty unless a list.
    pub fn entries(&self) -> &[ListEntry] {
        match &self.view {
            WidgetView::List { items } => items,
            _ => &[],
        }
    }

    pub fn error(plugin: &str, error: &dyn Display) -> Widget {
        Widget {
            title: format!("{plugin} ✗"),
            view: WidgetView::Text {
                body: error.to_string().replace('\t', "  "),
            },
        }
    }
}
