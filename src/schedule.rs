use chrono::serde::ts_seconds;
use chrono::{
    DateTime, DurationRound, Local, NaiveDateTime, TimeDelta, Utc, Weekday,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Unit {
    Minute,
    Hour,
    Day,
    Week,
}

impl Unit {
    fn parse(suffix: &str) -> Option<Unit> {
        match suffix {
            "m" => Some(Unit::Minute),
            "h" => Some(Unit::Hour),
            "d" => Some(Unit::Day),
            "w" => Some(Unit::Week),
            _ => None,
        }
    }

    fn length(self) -> TimeDelta {
        match self {
            Unit::Minute => TimeDelta::minutes(1),
            Unit::Hour => TimeDelta::hours(1),
            Unit::Day => TimeDelta::days(1),
            Unit::Week => TimeDelta::weeks(1),
        }
    }

    fn period_start(self, moment: NaiveDateTime) -> NaiveDateTime {
        match self {
            Unit::Week => moment.date().week(Weekday::Mon).first_day().into(),
            unit => moment.duration_trunc(unit.length()).unwrap_or(moment),
        }
    }
}

/// A plugin's `every` field, such as `1d` or `2w`. A plugin is due
/// again once `count` periods have passed since the start of the
/// period it last completed in.
#[derive(Clone, Copy)]
pub struct Cadence {
    count: i32,
    unit: Unit,
}

impl Cadence {
    pub fn parse(text: &str) -> Option<Cadence> {
        let suffix_start = text.find(|c: char| !c.is_ascii_digit())?;
        let (count, suffix) = text.split_at(suffix_start);
        Some(Cadence {
            count: count.parse().ok().filter(|&n| n > 0)?,
            unit: Unit::parse(suffix)?,
        })
    }

    fn next_due(self, completed: NaiveDateTime) -> Option<NaiveDateTime> {
        let start = self.unit.period_start(completed);
        start.checked_add_signed(self.unit.length().checked_mul(self.count)?)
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
