use std::fmt::Display;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, TimeZone};

/// The Windows software writes world time into automatic exports and the local time into exports
/// of a chart.
#[derive(Clone, Copy)]
pub(crate) enum Clock {
    World,
    Local,
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|now| i64::try_from(now.as_millis()).ok())
        .unwrap_or(0)
}

/// The sample's second with the milliseconds of the clock.
pub(crate) fn now_near(second: u64) -> i64 {
    let second = i64::try_from(second).unwrap_or(0).saturating_mul(1000);
    let now = now();
    if now.abs_diff(second) < 2000 {
        now
    } else {
        second
    }
}

impl Clock {
    fn text(self, milliseconds: i64, form: &str) -> String {
        fn of<Z: TimeZone<Offset: Display>>(time: &DateTime<Z>, form: &str) -> String {
            time.format(form).to_string()
        }
        let Some(time) = DateTime::from_timestamp_millis(milliseconds) else {
            return String::new();
        };
        match self {
            Self::World => of(&time, form),
            Self::Local => of(&time.with_timezone(&Local), form),
        }
    }

    /// A time in a CSV file: 2026-12-27 16:46:32,764.
    pub(crate) fn row(self, milliseconds: i64) -> String {
        self.text(milliseconds, "%Y-%m-%d %H:%M:%S,%3f")
    }

    /// The time of a point in XML and JSON.
    pub(crate) fn point(self, milliseconds: i64) -> String {
        self.text(milliseconds, "%Y-%m-%dT%H:%M:%S%.3f")
    }

    /// When a file was written, with the distance to world time.
    pub(crate) fn written(self, milliseconds: i64) -> String {
        self.text(milliseconds, "%Y-%m-%dT%H:%M:%S%.3f%:z")
    }
}
