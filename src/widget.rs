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
    List { items: Vec<String> },
    Grid { rows: Vec<Vec<f64>> },
    Sparkline { values: Vec<u64> },
    Gauge { ratio: f64, label: Option<String> },
}

impl Widget {
    pub fn error(plugin: &str, error: &dyn Display) -> Widget {
        Widget {
            title: format!("{plugin} ✗"),
            view: WidgetView::Text {
                body: error.to_string().replace('\t', "  "),
            },
        }
    }
}
