use coldplate_i18n::trf;
use coldplate_proto::octo::Status;

pub(crate) fn software_values(status: &Status) -> impl Iterator<Item = (usize, String)> {
    status
        .software_sensors
        .iter()
        .zip(status.software_units)
        .enumerate()
        .filter_map(|(index, (value, unit))| Some((index + 1, with_unit(value.as_ref()?.0, unit))))
}

fn with_unit(raw: i16, unit: u8) -> String {
    let (decimals, unit) = match unit {
        0 => (0, ""),
        1 => (1, ""),
        2 => (2, ""),
        3 => (2, " °C"),
        4 => (0, " rpm"),
        5 => (2, " %"),
        6 => (1, " l/h"),
        7 => (0, " W"),
        8 => (1, " µS/cm"),
        // i18n: coldplatectl status, after a number from the device; {0} is the code of a unit Coldplate does not know
        _ => return format!("{raw:6}{}", trf(" (unknown unit {0})", &[&unit])),
    };
    let value = f64::from(raw) / 10f64.powi(decimals);
    format!("{value:6.*}{unit}", decimals as usize)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::octo::{STATUS_REPORT_ID, STATUS_REPORT_LEN};

    use super::*;

    #[test]
    fn software_sensors_print_with_the_unit_the_octo_reports() {
        let mut report = vec![0; STATUS_REPORT_LEN];
        report[0] = STATUS_REPORT_ID;
        let sent: [(i16, u8, &str); 11] = [
            (1234, 0, "  1234"),
            (-5, 1, "  -0.5"),
            (250, 2, "  2.50"),
            (2350, 3, " 23.50 °C"),
            (1480, 4, "  1480 rpm"),
            (1385, 5, " 13.85 %"),
            (865, 6, "  86.5 l/h"),
            (45, 7, "    45 W"),
            (123, 8, "  12.3 µS/cm"),
            (77, 9, "    77 (unknown unit 9)"),
            (0x7FFF, 3, ""),
        ];
        for (index, (raw, unit, _)) in sent.iter().enumerate() {
            report[0x45 + 2 * index..][..2].copy_from_slice(&raw.to_be_bytes());
            report[0x65 + index] = *unit;
        }
        for index in sent.len()..16 {
            report[0x45 + 2 * index..][..2].copy_from_slice(&[0x7F, 0xFF]);
        }
        let status = Status::parse(&report).unwrap();
        let printed: Vec<_> = software_values(&status).collect();
        let expected: Vec<_> = (1..)
            .zip(sent.map(|(.., text)| text.to_owned()))
            .take(10)
            .collect();
        assert_eq!(printed, expected);
        assert_eq!(Status::parse(&status.to_report()).unwrap(), status);
    }
}
