use coldplate_proto::{
    aquaero, aquastream_xt, d5next, farbwerk360, highflow, leakshield, octo, quadro,
};

use super::{
    AQUAERO, AQUASTREAM_XT, D5_NEXT, FARBWERK_360, HIGH_FLOW, LEAKSHIELD, OCTO, QUADRO, board, word,
};

const D5_FAN_SPEED: u32 = 1 << 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Turn {
    pub power: u16,
    pub current: u16,
    pub rpm: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    pub firmware: u16,
    pub starts: Option<u32>,
    pub warm: Vec<Option<i32>>,
    pub flow: Option<u32>,
    pub outs: Vec<Turn>,
    pub pump_rpm: Option<u32>,
    pub alarm: u32,
    pub pressure: Option<[i32; 3]>,
}

fn degrees(values: &[Option<octo::Temperature>]) -> Vec<Option<i32>> {
    values.iter().map(|v| v.map(|t| i32::from(t.0))).collect()
}

fn raw(values: &[Option<i16>]) -> Vec<Option<i32>> {
    values.iter().map(|v| v.map(i32::from)).collect()
}

fn moving(flow: u32) -> Option<u32> {
    (flow > 0).then_some(flow)
}

fn turns(product: u16, report: &[u8]) -> Vec<Turn> {
    board(product).map_or_else(Vec::new, |board| {
        board
            .outs
            .iter()
            .map(|out| Turn {
                power: word(report, out.status),
                current: word(report, out.status + 4),
                rpm: word(report, out.status + 8),
            })
            .collect()
    })
}

pub(crate) fn reading(product: u16, report: &[u8]) -> Option<Reading> {
    let mut seen = Reading {
        outs: turns(product, report),
        ..Reading::default()
    };
    match product {
        OCTO => {
            let s = octo::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.starts = Some(s.starts);
            seen.warm = degrees(&s.temperatures);
            seen.flow = moving(s.flow_decilitres_per_hour.into());
            seen.alarm = s.alarms_now.0.into();
        }
        QUADRO => {
            let s = quadro::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.starts = Some(s.power_ups);
            seen.warm = degrees(&s.temperatures);
            seen.flow = moving(s.flow_decilitres_per_hour.into());
        }
        D5_NEXT => {
            let s = d5next::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.starts = Some(s.power_cycles);
            seen.warm = raw(&[s.coolant_centidegrees]);
            seen.flow = s.flow_decilitres_per_hour.and_then(|f| moving(f.into()));
            seen.pump_rpm = Some(s.pump.rpm.into());
            seen.alarm = s.alarm_word.unwrap_or(0);
        }
        HIGH_FLOW => {
            let s = highflow::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.warm = degrees(&[s.internal, s.external]);
            seen.flow = s.flow_decilitres_per_hour.and_then(|f| moving(f.into()));
            seen.alarm = s.alarms.0.into();
        }
        LEAKSHIELD => {
            let s = leakshield::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.warm = raw(&s.temperatures_centidegrees);
            seen.pressure = Some([
                s.pressure_decimillibar.into(),
                s.pressure_min_decimillibar.into(),
                s.pressure_max_decimillibar.into(),
            ]);
        }
        AQUAERO => {
            let s = aquaero::Readings::from_report(report).ok()?;
            seen.firmware = s.status.firmware;
            seen.warm = raw(&s.temperatures);
            seen.warm.extend(raw(&s.expansion_temperatures));
            seen.flow = s.flows.iter().flatten().find_map(|&f| moving(f.into()));
            seen.outs = s
                .fans
                .iter()
                .take(aquaero::OUTPUT_COUNT)
                .map(|fan| {
                    fan.map_or_else(Turn::default, |fan| Turn {
                        power: fan.power_centipercent,
                        current: fan.current_milliamps,
                        rpm: fan.rpm,
                    })
                })
                .collect();
        }
        AQUASTREAM_XT => {
            let at = aquastream_xt::SERIAL_OFFSET;
            let serial = u16::from_le_bytes([*report.get(at)?, *report.get(at + 1)?]);
            let s = aquastream_xt::Status::parse(report, serial).ok()?;
            seen.firmware = s.firmware;
            seen.warm = raw(&[s.coolant_centidegrees, s.external_centidegrees]);
            seen.pump_rpm = s.pump_rpm;
            seen.outs = vec![Turn {
                power: s.fan_output_hundredths,
                current: 0,
                rpm: s.fan_rpm.unwrap_or(0).try_into().unwrap_or(u16::MAX),
            }];
        }
        FARBWERK_360 => {
            let s = farbwerk360::Status::parse(report).ok()?;
            seen.firmware = s.firmware;
            seen.warm = degrees(&s.temperatures);
        }
        _ => {
            if report.first() != Some(&1) || report.len() < 0x1C {
                return None;
            }
            seen.firmware = word(report, 0x0D);
        }
    }
    Some(seen)
}

pub(crate) fn serious(product: u16, settings: &[u8], alarm: u32) -> u32 {
    if product == D5_NEXT && word(settings, 0x320) & 8 == 0 {
        alarm & !D5_FAN_SPEED
    } else {
        alarm
    }
}
