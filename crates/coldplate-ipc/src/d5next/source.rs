use coldplate_proto::d5next::{Channel, Mode, SOFTWARE_SENSOR_COUNT, Settings, Status};

use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub coolant: bool,
    pub software: [bool; SOFTWARE_SENSOR_COUNT],
}

impl From<&Status> for Inputs {
    fn from(status: &Status) -> Self {
        Self {
            coolant: status.coolant_centidegrees.is_some(),
            software: status.software_sensors.map(|sensor| sensor.is_some()),
        }
    }
}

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

pub fn missing_source(settings: &Settings, channel: Channel, inputs: Inputs) -> Vec<String> {
    let Some(source) = source_missing(settings, channel, inputs) else {
        return Vec::new();
    };
    let fallback = settings.setup(channel).fallback_centipercent;
    let power = format!("{}.{:02} %", fallback / 100, fallback % 100);
    let name = match source {
        0 => tr("coolant"),
        n => trf("software sensor {0}", &[&n]),
    };
    let mut lines = vec![match channel {
        // i18n: {0} is a source number, {1} the sensor it probably means, {2} a power such as 30.00 %
        Channel::Pump => trf(
            "The pump controller's source {0} ({1}, unconfirmed) reads missing. The pump is expected to run at its fallback power of {2}.",
            &[&source, &name, &power],
        ),
        // i18n: {0} is a source number, {1} the sensor it probably means, {2} a power such as 30.00 %
        Channel::Fan => trf(
            "The fan controller's source {0} ({1}, unconfirmed) reads missing. The fan is expected to run at its fallback power of {2}.",
            &[&source, &name, &power],
        ),
    }];
    if source != 0 {
        lines.push(tr(
            "Coldplate does not send software sensors to the D5 NEXT, so a controller on one gets no value from Coldplate.",
        ));
    }
    lines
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
        let pump = missing_source(&settings, Channel::Pump, missing);
        assert_eq!(pump.len(), 2);
        assert!(pump[0].contains("source 1") && pump[0].contains("60.00 %"));
        let fan = missing_source(&settings, Channel::Fan, missing);
        assert_eq!(fan.len(), 1);
        assert!(fan[0].contains("source 0") && fan[0].contains("30.00 %"));

        status.coolant_centidegrees = Some(2800);
        status.software_sensors[0] = Some(3000);
        let back = Inputs::from(&status);
        assert!(missing_source(&settings, Channel::Pump, back).is_empty());
        assert!(missing_source(&settings, Channel::Fan, back).is_empty());

        bytes[0x96] = 0;
        bytes[0x41] = 0;
        seal_report(&mut bytes);
        let preset = Settings::from_report(&bytes).unwrap();
        for channel in Channel::ALL {
            assert!(missing_source(&preset, channel, missing).is_empty());
        }
    }
}
