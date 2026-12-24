use coldplate_proto::d5next::{Channel, Mode, SOFTWARE_SENSOR_COUNT, Settings, Status};

use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub coolant: bool,
    pub flow: bool,
    pub software: [bool; SOFTWARE_SENSOR_COUNT],
}

impl From<&Status> for Inputs {
    fn from(status: &Status) -> Self {
        Self {
            coolant: status.coolant_centidegrees.is_some(),
            flow: status.flow_decilitres_per_hour.is_some(),
            software: status.software_sensors.map(|sensor| sensor.is_some()),
        }
    }
}

pub const LOWEST_FLOW_WITHOUT_A_SENSOR: u16 = 800;

pub fn source_missing(settings: &Settings, channel: Channel, inputs: Inputs) -> Option<u16> {
    let control = settings.control(channel);
    if !matches!(control.mode, Mode::TargetTemperature | Mode::Curve) {
        return None;
    }
    let source = control.source.0;
    let present = match source {
        0 => inputs.coolant,
        n @ 1..=8 => inputs.software[usize::from(n) - 1],
        _ => return None,
    };
    (!present).then_some(source)
}

pub fn missing_source(settings: &Settings, channel: Channel, inputs: Inputs) -> Option<String> {
    let control = settings.control(channel);
    if control.mode == Mode::Flow {
        return flow_problem(settings, control.flow_decilitres?, inputs.flow);
    }
    let source = source_missing(settings, channel, inputs)?;
    let reading = match source {
        0 => tr("The coolant temperature is missing."),
        n => trf(
            "Software sensor {0} (numbering unconfirmed) has no reading, and Coldplate cannot send one to the D5 NEXT.",
            &[&n],
        ),
    };
    let fallback = settings.setup(channel).fallback_centipercent;
    let power = format!("{}.{:02} %", fallback / 100, fallback % 100);
    let expected = match channel {
        // i18n: {0} is a power such as 30.00 %
        Channel::Pump => trf(
            "Expect the pump to use its fallback power of {0}.",
            &[&power],
        ),
        // i18n: {0} is a power such as 30.00 %
        Channel::Fan => trf(
            "Expect the fan to use its fallback power of {0}.",
            &[&power],
        ),
    };
    Some(format!("{reading} {expected}"))
}

fn flow_problem(settings: &Settings, target: u16, measured: bool) -> Option<String> {
    let too_low =
        settings.measures_flow_without_a_sensor() && target < LOWEST_FLOW_WITHOUT_A_SENSOR;
    let consequence = if !measured {
        let minimum = settings.setup(Channel::Pump).minimum_centipercent;
        // i18n: {0} is a power such as 30.00 %
        trf(
            "The pump reports no flow. In this mode it may then stay at its minimum power of {0}.",
            &[&format!("{}.{:02} %", minimum / 100, minimum % 100)],
        )
    } else if too_low {
        tr(
            "Without a flow reading the pump may stay at its minimum power instead of the fallback power.",
        )
    } else {
        return None;
    };
    if !too_low {
        return Some(consequence);
    }
    let target = tr(
        "Without a flow sensor the pump shows no flow below 80 l/h (21 US gal/h). Choose a higher target.",
    );
    Some(format!("{target} {consequence}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    #[test]
    fn a_missing_source_names_the_fallback_each_controller_runs_at() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x96] = 2;
        bytes[0x99..0x9b].copy_from_slice(&1_u16.to_be_bytes());
        bytes[0x3d..0x3f].copy_from_slice(&6000_u16.to_be_bytes());
        bytes[0x41] = 1;
        bytes[0x34..0x36].copy_from_slice(&3000_u16.to_be_bytes());
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let mut status = Status {
            coolant_centidegrees: None,
            ..Default::default()
        };
        status.software_sensors[7] = Some(2500);
        let missing = Inputs::from(&status);
        let pump = missing_source(&settings, Channel::Pump, missing).unwrap();
        assert!(pump.contains("Software sensor 1") && pump.contains("60.00 %"));
        let fan = missing_source(&settings, Channel::Fan, missing).unwrap();
        assert!(fan.contains("coolant") && fan.contains("30.00 %"));

        status.coolant_centidegrees = Some(2800);
        status.software_sensors[0] = Some(3000);
        let back = Inputs::from(&status);
        assert!(missing_source(&settings, Channel::Pump, back).is_none());
        assert!(missing_source(&settings, Channel::Fan, back).is_none());

        bytes[0x96] = 3;
        bytes[0x39..0x3b].copy_from_slice(&2500_u16.to_be_bytes());
        for (target, sensor, flow, expected) in [
            (700, 0, Some(900), &["80 l/h", "minimum power"][..]),
            (700, 0, None, &["80 l/h", "25.00 %"]),
            (700, 1, Some(900), &[]),
            (1000, 0, Some(900), &[]),
            (1000, 0, None, &["25.00 %"]),
        ] {
            bytes[0xeb..0xed].copy_from_slice(&u16::to_be_bytes(target));
            bytes[0x2a] = sensor;
            seal_report(&mut bytes);
            let settings = Settings::from_report(&bytes).unwrap();
            status.flow_decilitres_per_hour = flow;
            let note = missing_source(&settings, Channel::Pump, Inputs::from(&status));
            assert_eq!(note.is_none(), expected.is_empty());
            for part in expected {
                assert!(note.as_ref().unwrap().contains(part));
            }
        }

        bytes[0x96] = 0;
        bytes[0x41] = 0;
        seal_report(&mut bytes);
        let preset = Settings::from_report(&bytes).unwrap();
        for channel in Channel::ALL {
            assert!(missing_source(&preset, channel, missing).is_none());
        }
    }
}
