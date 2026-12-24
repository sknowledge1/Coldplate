use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::{FAN_POWER_OFFSET, Settings as Stream};
use coldplate_proto::checksum::report_checksum_is_valid;
use coldplate_proto::octo::{self, OVERRIDE_CHANNELS, Override, Status as OctoStatus};
use coldplate_proto::{aquaero, d5next, farbwerk360, highflow, quadro};

use super::readings::{Reading, Turn, reading};
use super::{
    AQUAERO, AQUASTREAM_XT, Board, CONTROL, Called, D5_NEXT, FALLBACK, FARBWERK_360, FULL,
    HIGH_FLOW, HOT, LEAKSHIELD, MAXIMUM, MISSING, MODE, OCTO, POINTS, POWERS, PRESET, PUMP_FLOOR,
    QUADRO, REST, SOURCE, STARTUP, WARMTHS, board, forms, put, seal, word,
};

const D5_NEXT_STRUCTURE: u16 = 3;

pub(crate) type Patch = (usize, Vec<u8>);

pub(crate) fn two(at: usize, value: u16) -> Patch {
    (at, value.to_be_bytes().to_vec())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Fan,
    Pump,
    Still,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Aquabus,
    NoSpeed,
    SpeedAlarm,
    FlowAlarm,
    WarmAlarm,
    HiddenAlarms,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lane {
    pub role: Role,
    pub rest: u16,
    pub floor: u16,
    pub why: Option<Why>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Facts {
    pub product: u16,
    pub firmware: u16,
    pub settings: Vec<u8>,
    pub names: Vec<u8>,
    pub status: Vec<u8>,
    pub start: Reading,
    pub overrides: Option<[Override; OVERRIDE_CHANNELS]>,
    pub called: Vec<Called>,
    pub aquabus: bool,
    pub alarms_off: bool,
    pub flow_alarm: bool,
    pub warm_alarm: bool,
    pub truth: bool,
    pub least: (u16, u16),
    pub found: Vec<Option<Turn>>,
    pub net: Option<bool>,
}

pub(crate) const WARMTH: [u16; POINTS] = [
    0, 500, 600, 800, 1_000, 1_200, 2_000, 2_500, 3_000, 3_500, 4_000, 4_500, 5_000, 6_000, 8_000,
    10_000,
];
impl Facts {
    pub fn new(product: u16, settings: &[u8], names: &[u8], status: &[u8]) -> Self {
        let mut facts = Self {
            product,
            settings: settings.to_vec(),
            names: names.to_vec(),
            ..Self::default()
        };
        facts.heard(status);
        facts
    }

    pub fn board(&self) -> Option<Board> {
        board(self.product).filter(|_| !self.aquabus)
    }

    pub fn heard(&mut self, report: &[u8]) {
        self.status = report.to_vec();
        self.start = reading(self.product, report).unwrap_or_default();
        self.firmware = self.start.firmware;
        if self.product == OCTO && self.firmware >= 1017 {
            self.overrides = OctoStatus::parse(report).ok().map(|s| s.overrides());
        }
    }

    pub fn unknown(&self) -> Option<String> {
        fn check<T, E: ToString>(read: Result<T, E>) -> Result<(), String> {
            read.map(drop).map_err(|e| e.to_string())
        }
        let missing = || tr("The settings could not be read.");
        let (settings, names) = (&self.settings[..], &self.names[..]);
        let read = match self.product {
            LEAKSHIELD => Ok(()),
            _ if settings.is_empty() => Err(missing()),
            OCTO => check(octo::Settings::from_report(settings))
                .and(check(octo::Names::from_report(names))),
            QUADRO => check(quadro::Settings::from_report(settings))
                .and(check(quadro::Names::from_report(names))),
            HIGH_FLOW => check(highflow::Settings::from_report(settings))
                .and(check(highflow::Names::from_report(names))),
            D5_NEXT => check(d5next::Settings::from_report(settings)).and_then(|()| {
                let found = word(settings, 1);
                (found == D5_NEXT_STRUCTURE).then_some(()).ok_or_else(|| {
                    trf(
                        "the settings use structure version {0}, but only version {1} is understood",
                        &[&found, &D5_NEXT_STRUCTURE],
                    )
                })
            }),
            FARBWERK_360 => check(farbwerk360::Settings::from_report(settings)),
            AQUASTREAM_XT => check(Stream::parse(settings)),
            AQUAERO => check(aquaero::Settings::from_report(settings)).and(check(
                aquaero::Status::from_report(&self.status).and_then(|s| s.writable_model()),
            )),
            _ => {
                let len = forms(self.product).and_then(|f| f.settings).map(|s| s.1);
                let whole = Some(settings.len()) == len && report_checksum_is_valid(settings);
                whole.then_some(()).ok_or_else(missing)
            }
        };
        let why = read.err()?;
        Some(trf("This device is only read: {0}", &[&why]))
    }

    pub fn called(&self, n: usize) -> Called {
        let built_in = board(self.product).is_some_and(|b| b.outs.get(n).is_some_and(|o| o.pump));
        if built_in {
            Called::Pump
        } else {
            self.called.get(n).copied().unwrap_or(Called::Unsure)
        }
    }

    pub fn turn(&self, n: usize) -> Option<Turn> {
        self.found.get(n).copied().flatten()
    }

    pub fn pump(&self, n: usize) -> bool {
        matches!(
            self.called(n),
            Called::Pump | Called::Shared | Called::Unsure
        ) || self
            .turn(n)
            .is_some_and(|t| t.rpm > 2_500 || t.rpm > 0 && t.current == 0 && t.power >= REST)
    }

    pub fn pump_turns(&self) -> bool {
        let outs = &self.start.outs;
        (0..board(self.product).map_or(0, |b| b.outs.len()))
            .any(|n| self.called(n) == Called::Pump && outs.get(n).is_some_and(|t| t.rpm > 0))
    }

    pub fn speed_alarm(&self, n: usize) -> bool {
        match self.product {
            OCTO => word(&self.settings, 0x650) & 1 << n != 0,
            D5_NEXT => n == 0 && word(&self.settings, 0x320) & 8 != 0,
            _ => false,
        }
    }

    pub fn hidden_alarms(&self) -> bool {
        self.product == QUADRO && !self.alarms_off
    }

    pub fn overridden(&self) -> bool {
        self.overrides
            .is_some_and(|all| all.iter().any(|o| *o != Override::NONE))
    }

    fn rest(&self, n: usize, present: u16) -> u16 {
        let moved = self
            .overrides
            .is_some_and(|all| all.get(n).is_some_and(|o| *o != Override::NONE));
        if moved || self.pump(n) && present == 0 {
            FULL
        } else {
            present.clamp(REST, FULL)
        }
    }

    pub fn lanes(&self) -> Vec<Lane> {
        let Some(board) = board(self.product) else {
            return Vec::new();
        };
        let present = &self.start.outs;
        (0..board.outs.len())
            .map(|n| {
                let rest = self.rest(n, present.get(n).map_or(FULL, |t| t.power));
                let pump = self.pump(n);
                let silent = self.turn(n).is_some_and(|t| t.rpm == 0);
                let still = |why| Lane {
                    role: Role::Still,
                    rest,
                    floor: rest,
                    why: Some(why),
                };
                if self.aquabus {
                    return still(Why::Aquabus);
                }
                if silent && self.called(n) != Called::Fan {
                    let floor = if self.called(n) == Called::Empty {
                        REST
                    } else {
                        rest
                    };
                    return Lane {
                        floor,
                        ..still(Why::NoSpeed)
                    };
                }
                let (floor, why) = if self.hidden_alarms() {
                    (rest, Some(Why::HiddenAlarms))
                } else if self.speed_alarm(n) {
                    (rest, Some(Why::SpeedAlarm))
                } else if pump && self.flow_alarm {
                    (rest, Some(Why::FlowAlarm))
                } else if self.warm_alarm {
                    (rest, Some(Why::WarmAlarm))
                } else {
                    (if pump { PUMP_FLOOR } else { 0 }, None)
                };
                let (fans, pumps) = self.least;
                Lane {
                    role: if pump { Role::Pump } else { Role::Fan },
                    rest,
                    floor: floor.max(if pump { pumps } else { fans }),
                    why,
                }
            })
            .collect()
    }

    pub fn patched(&self, base: &[u8], patches: &[Patch]) -> Vec<u8> {
        let mut report = base.to_vec();
        for (at, bytes) in patches {
            if let Some(place) = report.get_mut(*at..at + bytes.len()) {
                place.copy_from_slice(bytes);
            }
        }
        seal(self.product, &mut report);
        report
    }

    fn held(&self, pumps: Option<u16>) -> Vec<u8> {
        let mut patches = Vec::new();
        if let Some(board) = self.board() {
            for (n, (out, lane)) in board.outs.iter().zip(self.lanes()).enumerate() {
                let level = pumps.filter(|_| self.pump(n)).unwrap_or(lane.rest);
                let mut setup = vec![0; 7];
                put(&mut setup, MAXIMUM, FULL);
                put(&mut setup, FALLBACK, FULL);
                patches.push((out.setup, setup));
                patches.push((out.control + MODE, vec![0]));
                patches.push(two(out.control + PRESET, level));
            }
        }
        if let Some(byte) = self.stream_rest() {
            patches.push((FAN_POWER_OFFSET, vec![byte]));
        }
        if patches.is_empty() {
            return self.settings.clone();
        }
        self.patched(&self.settings, &patches)
    }

    pub fn frozen(&self) -> Vec<u8> {
        self.held(None)
    }

    pub fn safe(&self) -> Vec<u8> {
        self.held(Some(FULL))
    }

    pub fn freezes(&self) -> bool {
        self.board().is_some() || self.stream_rest().is_some()
    }

    pub fn stream_rest(&self) -> Option<u8> {
        if self.product != AQUASTREAM_XT {
            return None;
        }
        let settings = Stream::parse(&self.settings).ok()?;
        settings
            .fan_manual()
            .then(|| settings.fan_power_byte().max(153))
    }

    pub fn sensors(&self) -> Option<(usize, usize)> {
        let board = self.board()?;
        let sensors = board.sensors?;
        let fed = sensors.read(&self.status)?;
        let (first, count) = board.lights;
        let used = |source: u16| {
            board
                .outs
                .iter()
                .any(|o| word(&self.settings, o.control + SOURCE) == source)
                || (0..count).any(|n| word(&self.settings, first + 70 * n + 6) == source)
        };
        let mut free = (0..sensors.count)
            .rev()
            .filter(|&n| fed[n].0 == MISSING && !used(sensors.first_source + n as u16));
        Some((free.next()?, free.next()?))
    }

    pub fn source(&self, pump: bool) -> Option<u16> {
        if self.product == D5_NEXT {
            return Some(0);
        }
        let (fans, pumps) = self.sensors()?;
        let first = self.board()?.sensors?.first_source;
        Some(first + if pump { pumps } else { fans } as u16)
    }

    pub fn hot(&self) -> Option<i32> {
        let water = *self.start.warm.first()?;
        Some((water? + 300).min(HOT))
    }

    pub fn control(
        &self,
        n: usize,
        mode: u8,
        source: u16,
        points: &[(i16, u16); POINTS],
    ) -> Vec<u8> {
        let at = self.board().map_or(0, |b| b.outs[n].control);
        let mut record = self.settings[at..at + CONTROL].to_vec();
        record[MODE] = mode;
        put(&mut record, PRESET, FULL);
        put(&mut record, SOURCE, source);
        put(&mut record, STARTUP, points[0].0 as u16);
        for (i, (warmth, power)) in points.iter().enumerate() {
            put(&mut record, WARMTHS + 2 * i, *warmth as u16);
            put(&mut record, POWERS + 2 * i, *power);
        }
        record
    }

    pub fn follow_sensor(&self, n: usize, floor: u16) -> Option<Patch> {
        let points = WARMTH.map(|w| (w as i16, w.max(floor)));
        let source = self.source(self.pump(n))?;
        let at = self.board()?.outs[n].control;
        Some((at, self.control(n, 2, source, &points)))
    }

    pub fn follow_water(&self, n: usize, level: u16, hot: i32) -> Option<Patch> {
        let points = std::array::from_fn(|i| match i {
            0 => (0, level),
            1 => ((hot - 100) as i16, level),
            _ => ((hot + 100 * (i as i32 - 2)) as i16, FULL),
        });
        let at = self.board()?.outs[n].control;
        Some((at, self.control(n, 2, 0, &points)))
    }

    pub fn singles(&self) -> Vec<usize> {
        let lanes = self.lanes();
        let (mut all, rest): (Vec<_>, Vec<_>) = (0..lanes.len())
            .filter(|&n| lanes[n].role == Role::Fan)
            .partition(|&n| self.turn(n).is_some_and(|t| t.rpm > 0));
        all.extend(self.spare());
        all.extend(rest);
        all
    }

    pub fn fan(&self) -> Option<usize> {
        let lanes = self.lanes();
        let fan = |&n: &usize| lanes[n].role == Role::Fan;
        self.singles().into_iter().find(fan)
    }

    pub fn proof(&self, n: usize) -> Option<u16> {
        let level = self.lanes()[n].floor.max(REST);
        (level <= 9_000).then_some(level)
    }

    pub fn spare(&self) -> Option<usize> {
        self.board()?;
        (0..self.lanes().len())
            .find(|&n| self.called(n) == Called::Empty && self.turn(n).is_none_or(|t| t.rpm == 0))
    }
}
