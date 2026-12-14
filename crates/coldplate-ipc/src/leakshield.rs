use coldplate_proto::leakshield::{FEED_NONE, Status};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;

pub const PUMP_RPM_FLOOR: u16 = 1000;
pub const INTERVAL: u64 = 10;
pub const GENERIC_MPS: &str = "MPS";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub id: String,
    pub serial: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    pub pump: bool,
}

impl Input {
    pub fn encode(&self, reading: f64) -> Option<u16> {
        let value = if self.pump { reading } else { reading * 10.0 };
        let min = if self.pump { PUMP_RPM_FLOOR } else { 0 };
        (value.is_finite()
            && (f64::from(min)..=f64::from(FEED_NONE - 1)).contains(&value)
            && (value.round() - value).abs() < 0.000001)
            .then_some(value.round() as u16)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub pump: Option<String>,
    pub flow: Option<String>,
}

impl Sources {
    pub fn aquastream_flow(&self) -> bool {
        self.flow.as_deref().is_some_and(|id| {
            id.starts_with("host/aquastreamultimate/")
                || id.starts_with("host/hwmon/aquastreamultimate@")
        })
    }

    pub fn mps_warning(&self, inputs: &[Input]) -> Option<String> {
        let id = self.flow.as_deref()?;
        inputs
            .iter()
            .any(|i| !i.pump && i.id == id && i.model == GENERIC_MPS)
            .then(|| {
                tr("Only send this flow if your MPS is a flow meter. Its USB name does not say what it measures.")
            })
    }

    pub fn values(
        &self,
        inputs: &[Input],
        mut read: impl FnMut(&str) -> Option<f64>,
    ) -> Result<Values, String> {
        if self.pump.is_none() && self.flow.is_none() {
            return Err(tr("Choose a pump speed, a flow reading or both."));
        }
        let mut get = |id: &str, pump| {
            inputs
                .iter()
                .find(|i| i.pump == pump && i.id == id)
                .and_then(|i| i.encode(read(id)?))
                .ok_or_else(|| {
                    if pump {
                        tr("Choose a live pump reading between 1000 and 32766 rpm.")
                    } else {
                        tr("Choose a live flow reading between 0 and 3276.6 l/h.")
                    }
                })
        };
        Ok(Values {
            rpm: self.pump.as_ref().map(|id| get(id, true)).transpose()?,
            flow: self.flow.as_ref().map(|id| get(id, false)).transpose()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressureComparison {
    Within,
    Below,
    Above,
    Skipped,
}

impl PressureComparison {
    pub fn from_decimillibars(pressure: i16, minimum: i16, maximum: i16) -> Self {
        if matches!(pressure, i16::MIN | i16::MAX)
            || minimum < 0
            || maximum == i16::MAX
            || minimum >= maximum
        {
            Self::Skipped
        } else if pressure < minimum {
            Self::Below
        } else if pressure > maximum {
            Self::Above
        } else {
            Self::Within
        }
    }

    pub fn text(self) -> String {
        match self {
            // i18n: Coldplate's own comparison of a LEAKSHIELD's pressure with the minimum and maximum it reports
            Self::Within => tr("Within limits"),
            // i18n: Coldplate's own comparison of a LEAKSHIELD's pressure with the minimum it reports
            Self::Below => tr("Below minimum"),
            // i18n: Coldplate's own comparison of a LEAKSHIELD's pressure with the maximum it reports
            Self::Above => tr("Above maximum"),
            // i18n: Coldplate did not compare a LEAKSHIELD's pressure with its limits, because a value could not be read with certainty
            Self::Skipped => tr("Not compared"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values {
    pub rpm: Option<u16>,
    pub flow: Option<u16>,
}

impl Values {
    pub fn matches(self, status: &Status) -> bool {
        self.rpm.is_none_or(|rpm| status.pump_rpm == Some(rpm))
            && self
                .flow
                .is_none_or(|flow| status.flow_decilitres_per_hour == Some(flow))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub time: u64,
    pub values: Values,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    pub revision: u64,
    pub firmware: u16,
    pub inputs: Vec<Input>,
    pub active: Option<Sources>,
    pub sent: Option<Sent>,
    pub problem: String,
}
