use super::SoftwareSensor;
use crate::checksum::seal_report;
use crate::octo::Override;

/// The number of a software sensor as the QUADRO holds it, and the code of its unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoftwareValue {
    pub raw: i16,
    pub code: u8,
}

pub type SoftwareValues = [Option<SoftwareValue>; SoftwareSensor::COUNT];

pub fn software_sensor_packet(values: &SoftwareValues) -> [u8; 67] {
    let mut packet = [0; 67];
    packet[0] = 4;
    for (i, value) in values.iter().enumerate() {
        let word = value.map_or(0x7fff, |value| value.raw.clamp(-32766, 32766));
        packet[1 + 2 * i..3 + 2 * i].copy_from_slice(&word.to_be_bytes());
        packet[33 + i] = value.map_or(0, |value| value.code);
    }
    packet[49..65].fill(100);
    seal_report(&mut packet);
    packet
}

/// The four fans, then the LED strip.
pub type Overrides = [Override; 5];
pub const STRIP_CHANNEL: usize = 4;

pub fn override_packet(overrides: &Overrides) -> [u8; 33] {
    let mut packet = [0; 33];
    packet[0] = 0x0c;
    for (channel, one) in overrides.iter().enumerate() {
        let offsets = if channel == STRIP_CHANNEL {
            [0, 0]
        } else {
            [one.input_offset, one.output_offset]
        };
        let words = [offsets[0], offsets[1], one.output_scale];
        for (block, word) in words.into_iter().enumerate() {
            let at = 1 + 2 * (block * overrides.len() + channel);
            packet[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
    }
    seal_report(&mut packet);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_override_packet_has_the_recorded_bytes() {
        let packet = |input, output, scale| {
            let mut bytes = vec![0x0c];
            bytes.extend(
                [input, 0, 0, 0, 0, output, 0, 0, 0, 0]
                    .map(i16::to_be_bytes)
                    .concat(),
            );
            bytes.extend(
                [scale, 1000, 1000, 1000, 1000]
                    .map(i16::to_be_bytes)
                    .concat(),
            );
            bytes
        };
        for (input, output, scale, checksum) in [
            (550, 0, 1000, [0xd6, 0x15]),
            (0, -750, 1000, [0xc8, 0x53]),
            (0, 0, 1250, [0x30, 0x58]),
            (100, 0, 1000, [0x05, 0x97]),
            (0, 0, 1000, [0x4a, 0x97]),
        ] {
            let mut overrides = Overrides::default();
            overrides[0] = Override {
                input_offset: input,
                output_offset: output,
                output_scale: scale,
            };
            let recorded = [packet(input, output, scale), checksum.to_vec()].concat();
            assert_eq!(override_packet(&overrides), *recorded);
        }
        let mut strip = Overrides::default();
        strip[STRIP_CHANNEL] = Override {
            input_offset: 5,
            output_offset: 5,
            output_scale: 500,
        };
        let sent = override_packet(&strip);
        assert_eq!(sent[1..21], [0; 20]);
        assert_eq!(sent[21..29], [0x03, 0xe8].repeat(4));
        assert_eq!(sent[29..], [0x01, 0xf4, 0xe3, 0x97]);
    }

    #[test]
    fn a_packet_replaces_all_sixteen_slots_and_seals_the_extra_sixteen_bytes() {
        let mut values = SoftwareValues::default();
        let temperature = |raw| Some(SoftwareValue { raw, code: 3 });
        values[0] = temperature(-123);
        values[15] = temperature(2500);
        let packet = software_sensor_packet(&values);
        assert_eq!(&packet[..3], &[4, 0xff, 0x85]);
        assert_eq!(packet[3..31], [0x7f, 0xff].repeat(14));
        assert_eq!(&packet[31..34], &[0x09, 0xc4, 3]);
        assert_eq!(&packet[34..48], &[0; 14]);
        assert_eq!(packet[48], 3);
        assert_eq!(&packet[49..65], &[100; 16]);
        assert_eq!(&packet[65..], &[0x0a, 0xa6]);
    }

    #[test]
    fn a_missing_value_cannot_be_mistaken_for_a_temperature() {
        let mut values = SoftwareValues::default();
        let temperature = |raw| Some(SoftwareValue { raw, code: 3 });
        values[1] = temperature(i16::MAX);
        values[2] = temperature(i16::MIN);
        let packet = software_sensor_packet(&values);
        assert_eq!(&packet[1..7], &[0x7f, 0xff, 0x7f, 0xfe, 0x80, 0x02]);
        assert_eq!(&packet[33..36], &[0, 3, 3]);
    }
}
