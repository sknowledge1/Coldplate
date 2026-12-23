use coldplate_proto::d5next::{AlarmField, Settings};
use coldplate_proto::octo::Hsv;
use serde::{Deserialize, Serialize};

use super::{ProfileEdit, Snapshot, changes_fan};
use crate::i18n::tr;
use crate::{Request, SettingChange};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub enabled: bool,
    pub brightness: u8,
    pub effect: u8,
    pub hue: u16,
    pub saturation: u8,
}

impl From<&Settings> for Lighting {
    fn from(settings: &Settings) -> Self {
        let colour = settings.led_colour();
        Self {
            enabled: settings.leds_enabled(),
            effect: settings.led_effect(),
            hue: colour.hue,
            saturation: colour.saturation,
            brightness: colour.value,
        }
    }
}

impl Lighting {
    pub fn colour(self) -> Hsv {
        Hsv {
            hue: self.hue,
            saturation: self.saturation,
            value: self.brightness,
        }
    }

    pub fn set_rgb(&mut self, red: u8, green: u8, blue: u8) {
        let colour = Hsv::from_rgb(red, green, blue);
        self.brightness = colour.value;
        if self.brightness != 0 {
            self.hue = colour.hue;
            self.saturation = colour.saturation;
        }
    }

    pub fn apply_to(self, before: &Settings) -> Result<Settings, String> {
        before.with_lighting(self.enabled, self.effect, self.colour())
    }

    pub fn recovery(before: &Settings, saved: &Settings) -> Option<Self> {
        let lighting = Self::from(saved);
        let after = lighting.apply_to(before).ok()?;
        (before != &after).then_some(lighting)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
            Self::Lighting(edit) => snapshot.lighting(edit.lighting),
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
