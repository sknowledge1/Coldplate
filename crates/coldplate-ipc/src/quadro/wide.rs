use std::collections::HashSet;

use coldplate_proto::quadro::{SoftwareSensor, SoftwareValue};
use serde::{Deserialize, Serialize};

use super::{Feed, Feeds, Target, sent_as};
use crate::{Unit, values};

/// A source with a multiplier or an offset that does not fit a [`Feed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WideFeed {
    pub sensor: u8,
    pub source: String,
    pub scale: f64,
    pub offset: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WideFeeds {
    pub target: Target,
    pub slots: Vec<WideFeed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WideChange {
    pub before: Vec<WideFeed>,
    pub after: Vec<WideFeed>,
}

impl From<&Feed> for WideFeed {
    fn from(feed: &Feed) -> Self {
        Self {
            sensor: feed.sensor,
            source: feed.source.clone(),
            scale: f64::from(feed.thousandths) / 1000.0,
            offset: f64::from(feed.offset_hundredths) / 100.0,
        }
    }
}

impl WideFeed {
    pub const LIMIT: f64 = 1e9;

    pub fn off(sensor: u8) -> Self {
        Self {
            sensor,
            source: String::new(),
            scale: 1.0,
            offset: 0.0,
        }
    }

    /// The same as a [`Feed`], which older versions of Coldplate know too.
    pub fn narrow(&self) -> Option<Feed> {
        let whole = |value: f64, low: i32, high: i32| {
            let rounded = value.round();
            let fits = (value - rounded).abs() < 1e-6
                && (f64::from(low)..=f64::from(high)).contains(&rounded);
            fits.then_some(rounded as i32)
        };
        Some(Feed {
            sensor: self.sensor,
            source: self.source.clone(),
            thousandths: whole(self.scale * 1000.0, 1, 10_000)?,
            offset_hundredths: whole(self.offset * 100.0, -32766, 32766)?,
        })
    }

    /// What the QUADRO gets for a reading in hundredths of its unit.
    pub fn sent(&self, raw: i64, unit: Unit) -> Option<SoftwareValue> {
        if let Some(feed) = self.narrow() {
            return feed.sent(raw, unit);
        }
        let (code, places) = sent_as(unit)?;
        let scaled = raw as f64 / 100.0 * self.scale + self.offset;
        let shifted = values::to_held_unit(scaled, unit) * 10_f64.powi(places as i32);
        let cut = (shifted + shifted.signum() * 1e-6).trunc();
        (cut.abs() <= 32766.0).then_some(SoftwareValue {
            raw: cut as i16,
            code,
        })
    }
}

impl WideFeeds {
    pub fn valid(&self) -> bool {
        let mut used = HashSet::new();
        let limited = |value: f64| value.abs() <= WideFeed::LIMIT;
        !self.target.serial.is_empty()
            && !self.slots.is_empty()
            && self.slots.iter().all(|slot| {
                SoftwareSensor::from_number(usize::from(slot.sensor)).is_some()
                    && used.insert(slot.sensor)
                    && Feed::allowed(&slot.source)
                    && limited(slot.scale)
                    && limited(slot.offset)
            })
    }
}

/// All sources of one QUADRO, whichever list the service keeps each in.
#[derive(Debug, Clone, PartialEq)]
pub struct Sources {
    pub target: Target,
    pub slots: Vec<WideFeed>,
}

impl Sources {
    pub fn new(target: Target, narrow: &[Feed], wide: &[WideFeed]) -> Self {
        let mut slots: Vec<_> = narrow.iter().map(WideFeed::from).collect();
        slots.extend_from_slice(wide);
        slots.sort_by_key(|slot| slot.sensor);
        Self { target, slots }
    }

    pub fn slot(&self, sensor: u8) -> WideFeed {
        let mut slots = self.slots.iter();
        slots
            .find(|slot| slot.sensor == sensor)
            .cloned()
            .unwrap_or_else(|| WideFeed::off(sensor))
    }

    /// With this source instead, or without one if it is empty.
    pub fn with(&self, slot: WideFeed) -> Self {
        let mut after = self.clone();
        after.slots.retain(|other| other.sensor != slot.sensor);
        if !slot.source.is_empty() {
            after.slots.push(slot);
        }
        after.slots.sort_by_key(|slot| slot.sensor);
        after
    }

    fn lists(&self) -> (Vec<Feed>, Vec<WideFeed>) {
        let narrow = self.slots.iter().filter_map(WideFeed::narrow).collect();
        let wide = self.slots.iter().filter(|slot| slot.narrow().is_none());
        (narrow, wide.cloned().collect())
    }

    /// The request that replaces these sources. An older service gets no word of the wide ones.
    pub fn to(&self, after: &Self) -> crate::Request {
        let (before, wide_before) = self.lists();
        let (after, wide_after) = after.lists();
        let wide = !wide_before.is_empty() || !wide_after.is_empty();
        crate::Request::SetQuadroFeeds {
            target: self.target.clone(),
            before,
            after,
            wide: wide.then_some(WideChange {
                before: wide_before,
                after: wide_after,
            }),
        }
    }
}

/// Whether a change of sources does more than take some away.
pub fn adds_quadro_feed(before: &[Feed], after: &[Feed], wide: Option<&WideChange>) -> bool {
    after.iter().any(|slot| !before.contains(slot))
        || wide.is_some_and(|wide| wide.after.iter().any(|slot| !wide.before.contains(slot)))
}

/// The sources of each QUADRO in the two lists of the service.
pub fn sources(narrow: &[Feeds], wide: &[WideFeeds]) -> Vec<Sources> {
    let mut all: Vec<_> = narrow
        .iter()
        .map(|set| Sources::new(set.target.clone(), &set.slots, &[]))
        .collect();
    for set in wide {
        let mut same = all.iter_mut();
        match same.find(|one| one.target.serial == set.target.serial) {
            Some(one) => {
                *one = set
                    .slots
                    .iter()
                    .cloned()
                    .fold(one.clone(), |s, slot| s.with(slot))
            }
            None => all.push(Sources::new(set.target.clone(), &[], &set.slots)),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(scale: f64, offset: f64) -> WideFeed {
        WideFeed {
            sensor: 3,
            source: "hwmon/cpu/temp1".into(),
            scale,
            offset,
        }
    }

    #[test]
    fn only_what_an_older_version_cannot_store_is_wide() {
        for (scale, offset, narrow) in [
            (1.0, 0.0, Some((1000, 0))),
            (0.001, -327.66, Some((1, -32766))),
            (10.0, 327.66, Some((10_000, 32766))),
            (0.07, 0.29, Some((70, 29))),
            (0.0, 0.0, None),
            (-1.0, 0.0, None),
            (10.001, 0.0, None),
            (1.0, 0.125, None),
            (1.0, 327.67, None),
            (1e9, -1e9, None),
        ] {
            let feed = feed(scale, offset);
            let stored = feed.narrow();
            let numbers = stored
                .as_ref()
                .map(|f| (f.thousandths, f.offset_hundredths));
            assert_eq!(numbers, narrow, "{scale} {offset}");
            if let Some(stored) = &stored {
                assert_eq!(WideFeed::from(stored), feed);
            }
        }
    }

    #[test]
    fn a_wide_source_is_scaled_then_cut_and_never_clamped() {
        let sent = |scale, offset, hundredths, unit| {
            feed(scale, offset)
                .sent(hundredths, unit)
                .map(|value| (value.raw, value.code))
        };
        assert_eq!(sent(-1.0, 0.0, 2550, Unit::Celsius), Some((-2550, 3)));
        assert_eq!(sent(1.0, 0.125, 2000, Unit::Celsius), Some((2012, 3)));
        assert_eq!(sent(20.0, -300.0, 120_000, Unit::Rpm), Some((23_700, 4)));
        assert_eq!(sent(30.0, 0.0, 120_000, Unit::Rpm), None);
        assert_eq!(sent(1e9, 0.0, 100, Unit::Percent), None);
        assert_eq!(sent(0.0, 40.0, 100, Unit::Celsius), Some((4000, 3)));
        assert_eq!(sent(-1.0, 0.0, 100, Unit::Volt), None);
    }

    #[test]
    fn a_request_names_the_wide_list_only_where_one_is_involved() {
        let target = Target {
            serial: "00001-00002".into(),
            firmware: 1034,
            profile: None,
            demo: false,
        };
        let none = Sources::new(target, &[], &[]);
        let plain = none.with(feed(2.0, 0.0));
        let wide = none.with(feed(-2.0, 0.0));
        let lists = |request| match request {
            crate::Request::SetQuadroFeeds {
                before,
                after,
                wide,
                ..
            } => (before.len(), after.len(), wide),
            other => panic!("{other:?}"),
        };
        assert_eq!(lists(none.to(&plain)), (0, 1, None));
        let (before, after, change) = lists(plain.to(&wide));
        assert_eq!((before, after), (1, 0));
        let change = change.unwrap();
        assert_eq!((change.before.len(), change.after.len()), (0, 1));
        assert_eq!(wide.with(WideFeed::off(3)), none);
    }
}
