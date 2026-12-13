use coldplate_proto::highflow::Status;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub firmware: u16,
    pub litres: u32,
    pub impulses: u32,
    pub seconds: u32,
}

impl From<&Status> for Volume {
    fn from(status: &Status) -> Self {
        Self {
            firmware: status.firmware,
            litres: status.volume_litres,
            impulses: status.impulses,
            seconds: status.since_reset_seconds,
        }
    }
}

impl Volume {
    pub fn empty(self) -> bool {
        self.litres == 0 && self.impulses == 0 && self.seconds == 0
    }

    pub fn follows(self, before: Self) -> bool {
        self.firmware == before.firmware
            && self.litres >= before.litres
            && self.impulses >= before.impulses
            && self.seconds >= before.seconds
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetVolume {
    pub read: u32,
    pub before: Volume,
}

impl ResetVolume {
    pub fn approved(self, query: u32, reviewed: Volume, live: Volume) -> bool {
        self.read == query && self.before == reviewed && !reviewed.empty() && live.follows(reviewed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_requires_the_reviewed_measurements_and_the_same_counting_period() {
        let before = Volume {
            firmware: 1017,
            litres: 72,
            impulses: 48000,
            seconds: 1200,
        };
        let reset = ResetVolume { read: 4, before };
        let live = Volume {
            impulses: 48001,
            seconds: 1201,
            ..before
        };
        assert!(reset.approved(4, before, live));
        assert!(!reset.approved(3, before, live));
        assert!(!reset.approved(4, live, live));
        for changed in [
            Volume {
                firmware: 1018,
                ..live
            },
            Volume { litres: 0, ..live },
            Volume {
                impulses: 0,
                ..live
            },
            Volume { seconds: 0, ..live },
        ] {
            assert!(!reset.approved(4, before, changed));
        }
        let zero = Volume {
            litres: 0,
            impulses: 0,
            seconds: 0,
            ..before
        };
        assert!(
            !ResetVolume {
                read: 4,
                before: zero
            }
            .approved(4, zero, live)
        );
    }
}
