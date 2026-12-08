use chrono::serde::ts_seconds;
use chrono::{
    DateTime, DurationRound, Local, NaiveDateTime, TimeDelta, Utc, Weekday,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A plugin's `every` field, such as `1d` or `2w`. A plugin is due
/// again once `count` periods have passed since the start of the
/// period it last completed in.
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub struct Cadence {
    count: i32,
    period: TimeDelta,
}

impl TryFrom<String> for Cadence {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("bad every: {text}"))
    }
}

impl Cadence {
    pub fn parse(text: &str) -> Option<Cadence> {
        let suffix_start = text.find(|c: char| !c.is_ascii_digit())?;
        let (count, suffix) = text.split_at(suffix_start);
        Some(Cadence {
            count: count.parse().ok().filter(|&n| n > 0)?,
            period: match suffix {
                "m" => TimeDelta::minutes(1),
                "h" => TimeDelta::hours(1),
                "d" => TimeDelta::days(1),
                "w" => TimeDelta::weeks(1),
                _ => return None,
            },
        })
    }

    fn next_due(self, completed: NaiveDateTime) -> Option<NaiveDateTime> {
        let start = if self.period == TimeDelta::weeks(1) {
            completed.date().week(Weekday::Mon).first_day().into()
        } else {
            completed
                .duration_trunc(self.period)
                .unwrap_or(completed)
        };
        start.checked_add_signed(self.period.checked_mul(self.count)?)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(transparent)]
struct CompletedAt(#[serde(with = "ts_seconds")] DateTime<Utc>);

/// The vault's `.gnosis/runs.json`: when each plugin last finished
/// a run. Decides which plugins are due.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct RunLog {
    completed: BTreeMap<String, CompletedAt>,
}

impl RunLog {
    pub fn is_due(
        &self,
        plugin: &str,
        cadence: Cadence,
        now: DateTime<Local>,
    ) -> bool {
        match self.completed.get(plugin) {
            None => true,
            Some(CompletedAt(completed)) => cadence
                .next_due(completed.with_timezone(&Local).naive_local())
                .is_some_and(|next_due| now.naive_local() >= next_due),
        }
    }

    pub fn record(&mut self, plugin: &str, now: DateTime<Local>) {
        self.completed
            .insert(plugin.to_string(), CompletedAt(now.to_utc()));
    }
}
