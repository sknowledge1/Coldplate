use coldplate_proto::hid_descriptor::ReportKind;
use coldplate_proto::{
    aquaero, aquastream_xt, checksum, d5next, devices, farbwerk360, highflow, leakshield, octo,
    quadro,
};

use crate::record::Kind;

pub(crate) mod exec;
pub(crate) mod facts;
#[cfg(test)]
mod guest;
pub(crate) mod keep;
pub(crate) mod plan;
pub(crate) mod readings;
pub(crate) mod safety;
#[cfg(test)]
mod sim;
#[cfg(test)]
mod tests;
pub(crate) mod words;

pub(crate) const PUMP_FLOOR: u16 = 2_000;
pub(crate) const REST: u16 = 6_000;
pub(crate) const FULL: u16 = 10_000;
pub(crate) const HOT: i32 = 4_500;

pub(crate) const OCTO: u16 = octo::USB_PRODUCT_ID;
pub(crate) const QUADRO: u16 = quadro::USB_PRODUCT_ID;
pub(crate) const D5_NEXT: u16 = d5next::USB_PRODUCT_ID;
pub(crate) const HIGH_FLOW: u16 = highflow::USB_PRODUCT_ID;
pub(crate) const LEAKSHIELD: u16 = leakshield::USB_PRODUCT_ID;
pub(crate) const AQUAERO: u16 = aquaero::USB_PRODUCT_ID;
pub(crate) const AQUASTREAM_XT: u16 = aquastream_xt::USB_PRODUCT_ID;
pub(crate) const FARBWERK_360: u16 = farbwerk360::USB_PRODUCT_ID;
pub(crate) const VISION: u16 = devices::VISION;

pub(crate) const FLAGS: usize = 0;
pub(crate) const MINIMUM: usize = 1;
pub(crate) const MAXIMUM: usize = 3;
pub(crate) const FALLBACK: usize = 5;
pub(crate) const SETUP: usize = 9;

pub(crate) const MODE: usize = 0;
pub(crate) const PRESET: usize = 1;
pub(crate) const SOURCE: usize = 3;
pub(crate) const TARGET: usize = 5;
pub(crate) const GAINS: usize = 7;
pub(crate) const STARTUP: usize = 0x13;
pub(crate) const WARMTHS: usize = 0x15;
pub(crate) const POWERS: usize = 0x35;
pub(crate) const CONTROL: usize = 85;
pub(crate) const POINTS: usize = 16;

pub(crate) const BOOST: u8 = 2;
pub(crate) const HOLD: u8 = 1;
#[cfg(test)]
pub(crate) const NO_SOURCE: u16 = 0xFFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Called {
    Fan,
    Pump,
    Shared,
    Empty,
    Unsure,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Out {
    pub setup: usize,
    pub control: usize,
    pub status: usize,
    pub pump: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sensors {
    pub count: usize,
    pub first_source: u16,
    pub values: usize,
    pub units: usize,
    pub tail: usize,
}

impl Sensors {
    pub fn read(&self, status: &[u8]) -> Option<Feed> {
        let mut feed = NOT_FED;
        for (n, slot) in feed.iter_mut().enumerate() {
            let at = self.values + 2 * n;
            slot.0 = i16::from_be_bytes([*status.get(at)?, *status.get(at + 1)?]);
            slot.1 = *status.get(self.units + n)?;
        }
        Some(feed)
    }

    pub fn packet(&self, feed: &Feed) -> Vec<u8> {
        let mut packet = vec![4];
        packet.extend(feed.iter().flat_map(|(value, _)| value.to_be_bytes()));
        packet.extend(feed.iter().map(|&(_, unit)| unit));
        packet.extend(std::iter::repeat_n(100, self.tail));
        packet.extend([0, 0]);
        checksum::seal_report(&mut packet);
        packet
    }
}

pub(crate) const MISSING: i16 = 0x7FFF;
pub(crate) type Feed = [(i16, u8); 16];
pub(crate) const NOT_FED: Feed = [(MISSING, 0); 16];
pub(crate) const CELSIUS: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Board {
    pub outs: &'static [Out],
    pub sensors: Option<Sensors>,
    pub lights: (usize, usize),
}

const fn out(setup: usize, control: usize, status: usize, pump: bool) -> Out {
    Out {
        setup,
        control,
        status,
        pump,
    }
}

const fn row<const N: usize>(setup: usize, control: usize, status: usize) -> [Out; N] {
    let mut outs = [out(0, 0, 0, false); N];
    let mut n = 0;
    while n < N {
        outs[n] = out(setup + 9 * n, control + 85 * n, status + 13 * n, false);
        n += 1;
    }
    outs
}

static OCTO_OUTS: [Out; 8] = row(0x12, 0x5A, 0x7D);
static QUADRO_OUTS: [Out; 4] = row(0x12, 0x36, 0x70);
static D5_OUTS: [Out; 2] = [out(0x2F, 0x41, 0x5F, false), out(0x38, 0x96, 0x6C, true)];

pub(crate) fn board(product: u16) -> Option<Board> {
    Some(match product {
        OCTO => Board {
            outs: &OCTO_OUTS,
            sensors: Some(Sensors {
                count: 16,
                first_source: 5,
                values: 0x45,
                units: 0x65,
                tail: 0,
            }),
            lights: (0x307, 12),
        },
        QUADRO => Board {
            outs: &QUADRO_OUTS,
            sensors: Some(Sensors {
                count: 8,
                first_source: 5,
                values: 0x3C,
                units: 0x5C,
                tail: 16,
            }),
            lights: (0x18D, 8),
        },
        D5_NEXT => Board {
            outs: &D5_OUTS,
            sensors: None,
            lights: (0xF0, 8),
        },
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Forms {
    pub settings: Option<(u8, usize)>,
    pub names: Option<(u8, usize)>,
    pub sealed: bool,
    pub saves: bool,
    pub answers_status: bool,
}

pub(crate) fn forms(product: u16) -> Option<Forms> {
    let known = devices::lookup(product)?;
    let sealed = !matches!(product, AQUAERO | AQUASTREAM_XT);
    let settings = match product {
        OCTO => octo::SETTINGS_REPORT_LEN,
        QUADRO => quadro::SETTINGS_REPORT_LEN,
        D5_NEXT => d5next::SETTINGS_REPORT_LEN,
        HIGH_FLOW => highflow::SETTINGS_REPORT_LEN,
        AQUAERO => aquaero::SETTINGS_REPORT_LEN,
        AQUASTREAM_XT => aquastream_xt::SETTINGS_REQUEST_LEN,
        FARBWERK_360 => farbwerk360::SETTINGS_REPORT_LEN,
        VISION => 989,
        LEAKSHIELD => 0,
        _ => return None,
    };
    let names = match product {
        OCTO => octo::NAMES_REPORT_LEN,
        QUADRO => quadro::NAMES_REPORT_LEN,
        HIGH_FLOW => highflow::NAMES_REPORT_LEN,
        _ => 0,
    };
    let id = |known: Option<u8>, fixed: u8| known.unwrap_or(fixed);
    let first = match product {
        AQUAERO => 0x0B,
        AQUASTREAM_XT => 0x06,
        _ => 3,
    };
    Some(Forms {
        settings: (settings > 0).then(|| (id(known.reports.settings, first), settings)),
        names: (names > 0).then(|| (id(known.reports.names, 8), names)),
        sealed,
        saves: matches!(product, OCTO | QUADRO | D5_NEXT | HIGH_FLOW),
        answers_status: product == AQUASTREAM_XT,
    })
}

pub(crate) fn save_by_feature(product: u16, reports: &[(Kind, u8, u16)]) -> bool {
    let lists = |kind| reports.iter().any(|r| r.0 == kind && r.1 == 2);
    match (lists(Kind::Feature), lists(Kind::Output)) {
        (true, false) => true,
        (false, true) => false,
        _ => devices::lookup(product).and_then(|d| d.reports.save) == Some(ReportKind::Feature),
    }
}

pub(crate) fn word(report: &[u8], at: usize) -> u16 {
    report
        .get(at..at + 2)
        .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

pub(crate) fn put(report: &mut [u8], at: usize, value: u16) {
    if let Some(place) = report.get_mut(at..at + 2) {
        place.copy_from_slice(&value.to_be_bytes());
    }
}

pub(crate) fn seal(product: u16, report: &mut [u8]) {
    if !matches!(product, AQUAERO | AQUASTREAM_XT) {
        checksum::seal_report(report);
    }
}
