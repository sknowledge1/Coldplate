use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trc, trf};

pub const AUDIO_BANDS: [f64; 24] = [
    18.0, 40.0, 67.0, 100.0, 135.0, 180.0, 230.0, 300.0, 365.0, 450.0, 550.0, 660.0, 800.0, 950.0,
    1100.0, 1300.0, 1500.0, 1800.0, 2200.0, 2600.0, 3000.0, 3500.0, 4000.0, 4700.0,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Audio {
    pub enabled: bool,
    pub device: String,
    pub filters: Vec<AudioFilter>,
}

impl Default for Audio {
    fn default() -> Self {
        let filter = |id, name: String, bands: (u8, u8), sensitivity| AudioFilter {
            id,
            name,
            first_band: bands.0,
            last_band: bands.1,
            sensitivity,
        };
        Self {
            enabled: false,
            device: String::new(),
            filters: vec![
                // i18n: the name of the audio analysis's filter over the lowest bands
                filter(10, trc("audio filter", "Low"), (0, 5), 65.0),
                // i18n: the name of the audio analysis's filter over the middle bands
                filter(11, trc("audio filter", "Mid"), (6, 13), 60.0),
                // i18n: the name of the audio analysis's filter over the highest bands
                filter(12, trc("audio filter", "High"), (14, 23), 60.0),
            ],
        }
    }
}

impl Audio {
    pub fn new_filter(&self, name: &str) -> AudioFilter {
        AudioFilter {
            id: self
                .filters
                .iter()
                .map(|filter| filter.id + 1)
                .max()
                .unwrap_or(10)
                .max(10),
            name: name.to_string(),
            first_band: 0,
            last_band: 23,
            sensitivity: 70.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AudioFilter {
    pub id: u32,
    pub name: String,
    pub first_band: u8,
    pub last_band: u8,
    pub sensitivity: f64,
}

impl AudioFilter {
    pub fn tidy(&mut self) {
        let top = (AUDIO_BANDS.len() - 1) as u8;
        self.first_band = self.first_band.min(top);
        self.last_band = self.last_band.clamp(self.first_band, top);
        self.sensitivity = if self.sensitivity.is_finite() {
            self.sensitivity.clamp(0.0, 100.0)
        } else {
            70.0
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SoundSource {
    None,
    #[default]
    Both,
    Left,
    Right,
    Filter(u32),
}

impl SoundSource {
    pub fn key(self) -> String {
        match self {
            Self::None => "none".to_string(),
            Self::Both => "both".to_string(),
            Self::Left => "left".to_string(),
            Self::Right => "right".to_string(),
            Self::Filter(id) => format!("filter{id}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "none" => Self::None,
            "both" => Self::Both,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => {
                let digits = key.strip_prefix("filter")?;
                if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                Self::Filter(digits.parse().ok()?)
            }
        })
    }

    pub fn name(self, filters: &[AudioFilter]) -> String {
        match self {
            // i18n: the sound source of an LED controller: none, so the device gets no sound for it
            Self::None => tr("None"),
            // i18n: the sound source of an LED controller: the level of both channels mixed
            Self::Both => tr("Both channels"),
            // i18n: the sound source of an LED controller: the level of the left channel
            Self::Left => tr("Left channel"),
            // i18n: the sound source of an LED controller: the level of the right channel
            Self::Right => tr("Right channel"),
            Self::Filter(id) => match filters.iter().find(|filter| filter.id == id) {
                // i18n: {0} is the name of a filter of the audio analysis
                Some(filter) => trf("Filter: {0}", &[&filter.name]),
                // i18n: the sound source of an LED controller: a filter of the audio analysis that was removed; {0} is its number
                None => trf("Removed filter {0}", &[&id]),
            },
        }
    }
}

impl TryFrom<String> for SoundSource {
    type Error = String;

    fn try_from(key: String) -> Result<Self, Self::Error> {
        Self::from_key(&key).ok_or_else(|| format!("{key:?} is not a sound source"))
    }
}

impl From<SoundSource> for String {
    fn from(source: SoundSource) -> Self {
        source.key()
    }
}
