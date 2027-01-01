use coldplate_proto::aquaero::{
    AQUABUS_FAN_COUNT, NO_SOURCE, OUTPUT_COUNT, SOURCE_COUNT, SettingsError, TemperatureSource,
};
use serde::{Deserialize, Serialize};

use super::{Control, Followers, Snapshot, aquabus, idle, no_slots};
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SourceChange {
    pub outputs: [bool; OUTPUT_COUNT],
    pub curve: u16,
    pub from: u16,
    pub to: u16,
    #[serde(default, skip_serializing_if = "no_slots")]
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

impl SourceChange {
    pub fn group(&self) -> Followers {
        (self.outputs, self.aquabus)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SourceEdit {
    pub review: u32,
    pub change: SourceChange,
    pub fans_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slots_checked: bool,
}

impl Snapshot {
    fn curve_source(&self, curve: u16) -> Result<(Followers, u16), String> {
        let (group, profile) = self.fan_curve(curve, self.curve_followers(curve))?;
        let source = profile.source;
        if !self.may_follow(source) {
            return Err(SettingsError::CurveSource.to_string());
        }
        if !idle(group) {
            profile.check_shape().map_err(|e| e.to_string())?;
        }
        Ok((group, source))
    }

    /// The sensors with a reading that this curve can follow, then no source.
    pub fn curve_sources(&self, curve: u16) -> Result<Vec<SourceChange>, String> {
        let ((outputs, aquabus), from) = self.curve_source(curve)?;
        Ok((0..SOURCE_COUNT as u16)
            .filter(|&to| self.source_reading(to).is_some())
            .chain([NO_SOURCE])
            .map(|to| SourceChange {
                outputs,
                aquabus,
                curve,
                from,
                to,
            })
            .filter(|change| self.check_source_change(*change).is_ok())
            .collect())
    }

    pub fn check_source_change(&self, change: SourceChange) -> Result<(), String> {
        let (group, source) = self.curve_source(change.curve)?;
        let refuse = |e: SettingsError| Err(e.to_string());
        if group != change.group() {
            return refuse(SettingsError::SharedCurveAssignment);
        }
        if source != change.from {
            return refuse(SettingsError::SourceChanged);
        }
        if change.to == change.from {
            return refuse(SettingsError::SourceUnchanged);
        }
        if !self.may_follow(change.to) {
            return refuse(SettingsError::CurveSource);
        }
        self.check_curve_input(group, change.to)
    }

    pub fn check_source(&self, edit: SourceEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use this curve and that the new source is safe for every fan.",
            ));
        }
        aquabus::confirmed(edit.change.aquabus, edit.slots_checked)?;
        self.check_source_change(edit.change)
    }

    pub fn matches_source(&self, change: SourceChange) -> bool {
        self.curve_source(change.curve) == Ok((change.group(), change.to))
    }

    pub fn apply_source(&mut self, edit: SourceEdit) -> Result<SourceChange, String> {
        self.check_source(edit)?;
        let change = edit.change;
        let bank = self
            .controllers
            .as_mut()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let curve = &mut bank.curves[usize::from(change.curve - 1)];
        curve.source = change.to;
        let control = Control::Curve {
            number: change.curve,
            source: curve.source,
            start: curve.start,
        };
        self.follow(change.group(), control);
        Ok(SourceChange {
            from: change.to,
            to: change.from,
            ..change
        })
    }
}

pub fn source_name(raw: u16) -> String {
    match TemperatureSource::from_raw(raw) {
        Some(TemperatureSource::Input(n)) => trf("Temperature input {0}", &[&n]),
        Some(TemperatureSource::Expansion(n)) => trf("Expansion sensor {0}", &[&n]),
        Some(TemperatureSource::Software(n)) => trf("Software sensor {0}", &[&n]),
        Some(TemperatureSource::Virtual(n)) => trf("Virtual sensor {0}", &[&n]),
        // i18n: a value a controller measures; {0} is the number of its fan amplifier
        Some(TemperatureSource::Amplifier(n)) => trf("Fan amplifier temperature {0}", &[&n]),
        None if raw == 0xffff => tr("No source (0xffff)"),
        None => trf("Unknown source ({0})", &[&format!("{raw:#06x}")]),
    }
}

#[cfg(test)]
mod tests {
    use super::super::moves::tests::{fan_report, snapshot};
    use super::*;

    fn shown(source: u16, fans: &[usize]) -> Snapshot {
        let mut report = fan_report();
        let put = |report: &mut [u8], at: usize, word: u16| {
            report[at..at + 2].copy_from_slice(&word.to_be_bytes());
        };
        for index in 0..12 {
            let block = 0x20C + 20 * index;
            put(&mut report, block + 6, 10_000);
            let on = fans.contains(&(index + 1));
            put(&mut report, block + 0x10, if on { 0x5A } else { 0xFFFF });
        }
        put(&mut report, 0x6A4, source);
        put(&mut report, 0x6A6, 2500);
        for i in 0..16u16 {
            let at = 0x6A8 + 2 * usize::from(i);
            put(&mut report, at, 2000 + 400 * i);
            put(&mut report, at + 32, 600 * i);
        }
        let mut shown = snapshot(&report);
        shown.set_sources([Some(3000); SOURCE_COUNT]);
        shown
    }

    #[test]
    fn a_curve_follows_only_a_sensor_with_a_reading_and_goes_back() {
        for fans in [&[][..], &[3], &[1, 3], &[6], &[3, 6, 7]] {
            let mut shown = shown(0x12, fans);
            let found = shown.curve_sources(3).unwrap();
            let expected: Vec<u16> = (0x00..=0x0B)
                .chain(0x10..=0x19)
                .chain(0x2C..=0x2F)
                .chain([NO_SOURCE])
                .filter(|&to| to != 0x12)
                .collect();
            assert_eq!(found.iter().map(|c| c.to).collect::<Vec<_>>(), expected);
            let change = found.into_iter().find(|c| c.to == 0x18).unwrap();
            let edit = SourceEdit {
                review: 1,
                change,
                fans_only: true,
                slots_checked: true,
            };
            assert!(
                shown
                    .check_source(SourceEdit {
                        fans_only: false,
                        ..edit
                    })
                    .is_err()
            );
            let unchecked = shown.check_source(SourceEdit {
                slots_checked: false,
                ..edit
            });
            assert_eq!(unchecked.is_ok(), no_slots(&change.aquabus));
            for wrong in [
                SourceChange {
                    from: 0x13,
                    ..change
                },
                SourceChange { to: 0x12, ..change },
                SourceChange { to: 0x0C, ..change },
                SourceChange { to: 0x1A, ..change },
                SourceChange { to: 0x2B, ..change },
                SourceChange {
                    outputs: [true; OUTPUT_COUNT],
                    ..change
                },
                SourceChange { curve: 0, ..change },
                SourceChange { curve: 5, ..change },
            ] {
                assert!(shown.check_source_change(wrong).is_err(), "{wrong:?}");
            }
            let original = shown.clone();
            let undo = shown.apply_source(edit).unwrap();
            assert!(shown.matches_source(change));
            assert!(!original.matches_source(change));
            for &fan in fans {
                assert_eq!(shown.fan_control(fan as u8), shown.control_for(0x5A));
            }
            let mut silent = shown.clone();
            let mut sources = [Some(3000); SOURCE_COUNT];
            sources[0x12] = None;
            silent.set_sources(sources);
            assert_eq!(silent.check_source_change(undo).is_ok(), fans.is_empty());
            assert!(
                silent
                    .curve_sources(3)
                    .unwrap()
                    .iter()
                    .all(|c| c.to != 0x12)
            );
            shown
                .apply_source(SourceEdit {
                    change: undo,
                    ..edit
                })
                .unwrap();
            assert_eq!(shown, original);
        }
    }

    #[test]
    fn a_curve_can_leave_a_sensor_that_went_silent() {
        let mut shown = shown(0x12, &[3]);
        let mut sources = [Some(3000); SOURCE_COUNT];
        sources[0x12] = None;
        shown.set_sources(sources);
        assert!(shown.curve_sources(3).unwrap().iter().any(|c| c.to == 0x07));
    }

    #[test]
    fn a_curve_loses_its_source_while_it_drives_fans_and_gets_it_back() {
        for fans in [&[][..], &[3], &[3, 6]] {
            let mut shown = shown(0x12, fans);
            let original = shown.clone();
            let found = shown.curve_sources(3).unwrap();
            let edit = SourceEdit {
                review: 1,
                change: *found.last().unwrap(),
                fans_only: true,
                slots_checked: true,
            };
            assert_eq!(edit.change.to, NO_SOURCE);
            let undo = shown.apply_source(edit).unwrap();
            assert!(shown.matches_source(edit.change));
            let back = SourceEdit {
                change: undo,
                ..edit
            };
            shown.apply_source(back).unwrap();
            assert_eq!(shown, original);
        }
    }

    #[test]
    fn an_empty_curve_gets_a_source_and_loses_it_again() {
        let mut empty = shown(NO_SOURCE, &[]);
        let change = empty.curve_sources(3).unwrap()[0];
        assert_eq!((change.from, change.to), (NO_SOURCE, 0x00));
        let edit = SourceEdit {
            review: 1,
            change,
            fans_only: true,
            slots_checked: false,
        };
        let undo = empty.apply_source(edit).unwrap();
        assert_eq!(empty.check_source_change(undo), Ok(()));
        assert!(shown(NO_SOURCE, &[3]).curve_sources(3).is_ok());
        assert!(shown(0x0C, &[]).curve_sources(3).is_err());
        assert!(shown(0x0C, &[3]).curve_sources(3).is_err());
    }
}
