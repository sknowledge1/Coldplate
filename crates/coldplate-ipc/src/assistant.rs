use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Unit;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Access {
    pub control: bool,
    pub values: bool,
    pub announce: bool,
    pub profiles: BTreeSet<u8>,
    pub inputs: BTreeSet<String>,
    pub sources: Vec<RemoteValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct RemoteValue {
    pub id: String,
    pub name: String,
    pub unit: Unit,
    pub min_hundredths: i64,
    pub max_hundredths: i64,
    pub age: u16,
}

impl RemoteValue {
    pub fn host_id(&self) -> String {
        format!("remote/{}", self.id)
    }

    pub fn accepts(&self, value: f64) -> bool {
        value.is_finite()
            && (self.min_hundredths as f64 / 100.0..=self.max_hundredths as f64 / 100.0)
                .contains(&value)
    }

    pub fn valid(&self) -> bool {
        crate::play::is_id(&self.id)
            && self.id.len() <= 60
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 60
            && !self.name.chars().any(char::is_control)
            && self.min_hundredths < self.max_hundredths
            && self.min_hundredths >= -100_000_000_000
            && self.max_hundredths <= 100_000_000_000
            && (1..=600).contains(&self.age)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Command {
    LoadProfile {
        seen: u64,
        profile: u8,
    },
    SetInput {
        seen: u64,
        id: String,
        value: f64,
    },
    FeedValue {
        seen: u64,
        values: BTreeMap<String, Reading>,
    },
}

impl Command {
    pub fn seen(&self) -> u64 {
        match self {
            Self::LoadProfile { seen, .. }
            | Self::SetInput { seen, .. }
            | Self::FeedValue { seen, .. } => *seen,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    pub value: f64,
    pub unit: Unit,
}
