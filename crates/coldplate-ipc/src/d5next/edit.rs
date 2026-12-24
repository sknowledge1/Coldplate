use coldplate_proto::d5next::{AlarmField, LED_EFFECT_LEN, LED_PLACE_LEN, Settings};
use coldplate_proto::octo::{Hsv, LedRecord};
use serde::{Deserialize, Serialize};

use super::{ProfileEdit, Snapshot, changes_fan};
use crate::i18n::tr;
use crate::{D5_NEXT_EFFECTS_SINCE, Request, SettingChange, hex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    pub read: u32,
    pub offset: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmLimit {
    pub read: u32,
    pub limit: i16,
    #[serde(default)]
    pub source: LimitSource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LimitSource {
    #[default]
    New,
    Previous,
    Original,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
}

impl PageEdit {
    pub fn only_alarm_limit(&self, known: &Snapshot) -> Option<AlarmLimit> {
        let [change] = self.changes.as_slice() else {
            return None;
        };
        let limit = i16::try_from(change.value).ok()?;
        (change.name == AlarmField::CoolantLimit.name()).then(|| AlarmLimit {
            read: self.read,
            limit,
            source: if known.previous_alarm_limit == Some(limit) {
                LimitSource::Previous
            } else if known.original_alarm_limit == Some(limit) {
                LimitSource::Original
            } else {
                LimitSource::New
            },
        })
    }
}

impl From<AlarmLimit> for PageEdit {
    fn from(edit: AlarmLimit) -> Self {
        Self {
            read: edit.read,
            changes: vec![SettingChange {
                name: AlarmField::CoolantLimit.name().to_owned(),
                value: edit.limit.into(),
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    pub confirm_fan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PumpEdit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    pub confirm_pump: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub enabled: bool,
    pub brightness: u8,
    pub effect: u8,
    pub hue: u16,
    pub saturation: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightingField {
    Enabled,
    Brightness,
    Effect,
    Colour,
}

impl From<&Settings> for Lighting {
    fn from(settings: &Settings) -> Self {
        let record = settings.led_record();
        Self {
            enabled: settings.leds_enabled(),
            brightness: settings.led_brightness(),
            effect: record.effect,
            hue: record.colours[0].hue,
            saturation: record.colours[0].saturation,
            record: Some(hex::encode(&record.to_bytes()[LED_PLACE_LEN..])),
        }
    }
}

impl Lighting {
    fn record_on(&self, before: &Settings) -> Result<LedRecord, String> {
        let mut record = before.led_record();
        let Some(stored) = &self.record else {
            if self.effect != record.effect {
                return Err(tr(
                    "Update Coldplate, then open its window again to change this D5 NEXT effect.",
                ));
            }
            record.colours[0].hue = self.hue;
            record.colours[0].saturation = self.saturation;
            return Ok(record);
        };
        let mut bytes = record.to_bytes();
        hex::decode(stored)
            .filter(|stored| stored.len() == LED_EFFECT_LEN)
            .and_then(|stored| {
                bytes[LED_PLACE_LEN..].copy_from_slice(&stored);
                LedRecord::parse(&bytes)
            })
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))
    }

    pub fn apply_to(&self, before: &Settings) -> Result<Settings, String> {
        before.with_lighting(self.enabled, self.brightness, &self.record_on(before)?)
    }

    pub fn base_colour(settings: &Settings, protocol: u32) -> Hsv {
        if protocol < D5_NEXT_EFFECTS_SINCE {
            return Hsv {
                value: settings.led_brightness(),
                ..settings.led_record().colours[0]
            };
        }
        settings.led_colour()
    }

    pub fn with_base_colour(
        before: &Settings,
        protocol: u32,
        colour: Hsv,
    ) -> Result<Settings, String> {
        let mut record = before.led_record();
        if colour.value != 0 {
            let value = if protocol < D5_NEXT_EFFECTS_SINCE {
                record.colours[0].value
            } else {
                255
            };
            record.colours[0] = Hsv { value, ..colour };
        }
        before.with_lighting(before.leds_enabled(), colour.value, &record)
    }

    pub fn changes(before: &Settings, after: &Settings) -> Vec<LightingField> {
        let (old, new) = (before.led_record(), after.led_record());
        [
            (
                LightingField::Enabled,
                before.leds_enabled() != after.leds_enabled(),
            ),
            (
                LightingField::Brightness,
                before.led_brightness() != after.led_brightness(),
            ),
            (LightingField::Effect, old.effect != new.effect),
            (LightingField::Colour, old.colours[0] != new.colours[0]),
        ]
        .into_iter()
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
    }

    pub fn needs_record(before: &Settings, after: &Settings) -> bool {
        let mut old = before.led_record();
        let new = after.led_record();
        old.colours[0].hue = new.colours[0].hue;
        old.colours[0].saturation = new.colours[0].saturation;
        old.to_bytes()[LED_PLACE_LEN..] != new.to_bytes()[LED_PLACE_LEN..]
    }

    pub fn recovery(before: &Settings, saved: &Settings) -> Option<Self> {
        let lighting = Self::from(saved);
        let after = lighting.apply_to(before).ok()?;
        (before != &after).then_some(lighting)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingEdit {
    pub read: u32,
    pub lighting: Lighting,
}

pub enum Edit {
    Lighting(LightingEdit),
    Calibration(Calibration),
    Alarms(PageEdit),
    Display(PageEdit),
    Fan(FanEdit),
    Pump(PumpEdit),
    Profile(ProfileEdit),
}

impl Edit {
    pub fn read(&self) -> u32 {
        match self {
            Self::Calibration(edit) => edit.read,
            Self::Alarms(edit) | Self::Display(edit) => edit.read,
            Self::Lighting(edit) => edit.read,
            Self::Fan(edit) => edit.read,
            Self::Pump(edit) => edit.read,
            Self::Profile(edit) => edit.read,
        }
    }

    pub fn request(self, serial: String, query: u32) -> Request {
        match self {
            Self::Calibration(edit) => Request::CalibrateD5Next {
                serial,
                query,
                edit,
            },
            Self::Alarms(edit) => Request::SetD5NextAlarms {
                serial,
                query,
                edit,
            },
            Self::Display(edit) => Request::SetD5NextDisplay {
                serial,
                query,
                edit,
            },
            Self::Lighting(edit) => Request::SetD5NextLighting {
                serial,
                query,
                edit,
            },
            Self::Fan(edit) => Request::SetD5NextFan {
                serial,
                query,
                edit,
            },
            Self::Pump(edit) => Request::SetD5NextPump {
                serial,
                query,
                edit,
            },
            Self::Profile(edit) => Request::SwitchD5NextProfile {
                serial,
                query,
                edit,
            },
        }
    }

    pub fn apply(&self, snapshot: &Snapshot) -> Result<Settings, String> {
        match self {
            Self::Calibration(edit) => snapshot.calibrated(edit.offset),
            Self::Alarms(edit) => snapshot.alarms(&edit.changes),
            Self::Display(edit) => snapshot.display(&edit.changes),
            Self::Lighting(edit) => snapshot.lighting(&edit.lighting),
            Self::Fan(edit) if edit.confirm_fan => snapshot.fan(&edit.changes),
            Self::Fan(_) => Err(tr("Confirm that the D5 NEXT connector drives only a fan.")),
            Self::Pump(edit) if edit.confirm_pump => snapshot.pump(&edit.changes),
            Self::Profile(edit) if edit.confirm_pump => {
                let after = snapshot.switched(edit.profile)?;
                if !edit.confirm_fan
                    && snapshot
                        .current()
                        .is_none_or(|before| changes_fan(&before, &after))
                {
                    return Err(tr("Confirm that the D5 NEXT connector drives only a fan."));
                }
                Ok(after)
            }
            Self::Pump(_) | Self::Profile(_) => Err(tr(
                "Confirm the pump change and the lowest output it allows.",
            )),
        }
    }
}
