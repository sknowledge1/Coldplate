use super::{SoftwareSensor, Temperature};
use crate::checksum::seal_report;

pub type SoftwareValues = [Option<Temperature>; SoftwareSensor::COUNT];

pub fn software_sensor_packet(values: &SoftwareValues) -> [u8; 67] {
    let mut packet = [0; 67];
    packet[0] = 4;
    for (i, value) in values.iter().enumerate() {
        let word = value.map_or(0x7fff, |t| t.0.clamp(-32766, 32766));
        packet[1 + 2 * i..3 + 2 * i].copy_from_slice(&word.to_be_bytes());
        packet[33 + i] = if value.is_some() { 3 } else { 0 };
    }
    packet[49..65].fill(100);
    seal_report(&mut packet);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_replaces_all_sixteen_slots_and_seals_the_extra_sixteen_bytes() {
        let mut values = SoftwareValues::default();
        values[0] = Some(Temperature(-123));
        values[15] = Some(Temperature(2500));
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
        values[1] = Some(Temperature(i16::MAX));
        values[2] = Some(Temperature(i16::MIN));
        let packet = software_sensor_packet(&values);
        assert_eq!(&packet[1..7], &[0x7f, 0xff, 0x7f, 0xfe, 0x80, 0x02]);
        assert_eq!(&packet[33..36], &[0, 3, 3]);
    }
}
