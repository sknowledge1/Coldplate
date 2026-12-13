use super::index::{LedController, SoftwareSensor};
use super::status::Temperature;
use crate::checksum::crc16_usb;

const SOFTWARE_SENSOR_SELECTOR: u8 = 0x04;
const SOFTWARE_SENSOR_PACKET_LEN: usize = 51;
const NO_VALUE: i16 = 0x7FFF;

const UNIT_NONE: u8 = 0;
const UNIT_TEMPERATURE: u8 = 3;
const UNIT_RPM: u8 = 4;
const UNIT_PERCENT: u8 = 5;
const UNIT_FLOW: u8 = 6;
const UNIT_WATT: u8 = 7;

pub const SOFTWARE_SENSOR_LIMIT: i16 = NO_VALUE - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoftwareSensorValue {
    Temperature(Temperature),
    Percent(i16),
    Rpm(i16),
    Flow(i16),
    Watts(i16),
    Number(i16),
}

impl SoftwareSensorValue {
    fn raw(self) -> (i16, u8) {
        let (raw, unit) = match self {
            Self::Temperature(temperature) => (temperature.0, UNIT_TEMPERATURE),
            Self::Percent(percent) => (percent, UNIT_PERCENT),
            Self::Rpm(rpm) => (rpm, UNIT_RPM),
            Self::Flow(tenths) => (tenths, UNIT_FLOW),
            Self::Watts(watts) => (watts, UNIT_WATT),
            Self::Number(number) => (number, UNIT_NONE),
        };
        (
            raw.clamp(-SOFTWARE_SENSOR_LIMIT, SOFTWARE_SENSOR_LIMIT),
            unit,
        )
    }

    pub fn held(self) -> i16 {
        self.raw().0
    }
}

pub fn software_sensor_packet(
    values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
) -> [u8; SOFTWARE_SENSOR_PACKET_LEN] {
    let mut packet = [0u8; SOFTWARE_SENSOR_PACKET_LEN];
    packet[0] = SOFTWARE_SENSOR_SELECTOR;
    for (index, value) in values.iter().enumerate() {
        let (raw, unit) = value.map_or((NO_VALUE, UNIT_NONE), SoftwareSensorValue::raw);
        packet[1 + 2 * index..3 + 2 * index].copy_from_slice(&raw.to_be_bytes());
        packet[33 + index] = unit;
    }
    let checksum = crc16_usb(&packet[1..SOFTWARE_SENSOR_PACKET_LEN - 2]);
    packet[SOFTWARE_SENSOR_PACKET_LEN - 2..].copy_from_slice(&checksum.to_be_bytes());
    packet
}

const OVERRIDE_SELECTOR: u8 = 0x0C;
const OVERRIDE_PACKET_LEN: usize = 63;
pub const OVERRIDE_CHANNELS: usize = 10;
pub const FIRST_STRIP_CHANNEL: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Override {
    pub input_offset: i16,
    pub output_offset: i16,
    pub output_scale: i16,
}

impl Override {
    pub const OFFSET_LIMIT: f64 = 100.0;
    pub const SCALE_LIMIT: f64 = 10.0;

    pub fn typed_offset(value: f64) -> Option<i16> {
        (value.abs() <= Self::OFFSET_LIMIT).then(|| (value * 100.0).round() as i16)
    }

    pub fn typed_scale(value: f64) -> Option<i16> {
        (0.0..=Self::SCALE_LIMIT)
            .contains(&value)
            .then(|| (value * 1000.0).round() as i16)
    }

    pub const NONE: Self = Self {
        input_offset: 0,
        output_offset: 0,
        output_scale: 1000,
    };
}

impl Default for Override {
    fn default() -> Self {
        Self::NONE
    }
}

pub fn override_packet(overrides: &[Override; OVERRIDE_CHANNELS]) -> [u8; OVERRIDE_PACKET_LEN] {
    let mut packet = [0u8; OVERRIDE_PACKET_LEN];
    packet[0] = OVERRIDE_SELECTOR;
    for (channel, one) in overrides.iter().enumerate() {
        let one = if channel >= FIRST_STRIP_CHANNEL {
            Override {
                output_scale: one.output_scale,
                ..Override::NONE
            }
        } else {
            *one
        };
        let words = [one.input_offset, one.output_offset, one.output_scale];
        for (block, word) in words.into_iter().enumerate() {
            let at = 1 + 2 * (block * OVERRIDE_CHANNELS + channel);
            packet[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
    }
    let checksum = crc16_usb(&packet[1..OVERRIDE_PACKET_LEN - 2]);
    packet[OVERRIDE_PACKET_LEN - 2..].copy_from_slice(&checksum.to_be_bytes());
    packet
}

pub const SCREEN_PACKET_LEN: usize = 364;

pub fn screen_packet(
    controller: LedController,
    colours: &[[u8; 3]],
) -> Option<[u8; SCREEN_PACKET_LEN]> {
    if !(1..=90).contains(&colours.len()) {
        return None;
    }
    let mut packet = [0; SCREEN_PACKET_LEN];
    packet[..3].copy_from_slice(&[0x0b, controller.index() as u8, colours.len() as u8]);
    for (slot, &[red, green, blue]) in packet[4..].as_chunks_mut::<4>().0.iter_mut().zip(colours) {
        slot.copy_from_slice(&[0, green, red, blue]);
    }
    Some(packet)
}

const SOUND_SELECTOR: u8 = 0x0A;
const SOUND_PACKET_LEN: usize = 51;

pub fn sound_packet(levels: &[[u8; 4]; LedController::COUNT]) -> [u8; SOUND_PACKET_LEN] {
    let mut packet = [0u8; SOUND_PACKET_LEN];
    packet[0] = SOUND_SELECTOR;
    packet[1..SOUND_PACKET_LEN - 2].copy_from_slice(levels.as_flattened());
    let checksum = crc16_usb(&packet[1..SOUND_PACKET_LEN - 2]);
    packet[SOUND_PACKET_LEN - 2..].copy_from_slice(&checksum.to_be_bytes());
    packet
}

pub const DEVICE_QUERY: [u8; 2] = [0xC8, 0x64];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceInfo {
    pub serial: (u16, u16),
    pub hardware: u16,
    pub firmware: u16,
    pub active_profile: u8,
}

impl DeviceInfo {
    pub fn parse(packet: &[u8]) -> Option<Self> {
        if packet.len() != 12 || packet[0] != DEVICE_QUERY[1] {
            return None;
        }
        let word = |offset: usize| u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        Some(Self {
            serial: (word(1), word(3)),
            hardware: word(5),
            firmware: word(7),
            active_profile: packet[9],
        })
    }

    pub fn serial_text(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_packet_recorded_for_one_percent_value() {
        let mut expected = vec![0x04, 0x0D, 0xD2];
        expected.extend([0x7F, 0xFF].repeat(15));
        expected.push(0x05);
        expected.extend([0x00; 15]);
        expected.extend([0x62, 0x3E]);

        let mut values = [None; SoftwareSensor::COUNT];
        values[0] = Some(SoftwareSensorValue::Percent(3538));
        assert_eq!(
            software_sensor_packet(&values).as_slice(),
            expected.as_slice()
        );
    }

    #[test]
    fn sends_watts_and_numbers_whole_with_their_units_as_recorded() {
        let recorded = "04007b001a000c7fff7fff7fff7fff7fff7fff7fff7fff7fff7fff7fff7fff7fff\
                        03000700000000000000000000000000a809";
        let mut values = [None; SoftwareSensor::COUNT];
        values[0] = Some(SoftwareSensorValue::Temperature(Temperature(123)));
        values[1] = Some(SoftwareSensorValue::Number(26));
        values[2] = Some(SoftwareSensorValue::Watts(12));
        let packet: String = software_sensor_packet(&values)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(packet, recorded);
    }

    #[test]
    fn rpm_and_flow_carry_their_unit_bytes_as_recorded() {
        let mut values = [None; SoftwareSensor::COUNT];
        values[0] = Some(SoftwareSensorValue::Rpm(12));
        values[1] = Some(SoftwareSensorValue::Flow(123));
        let packet = software_sensor_packet(&values);
        assert_eq!(&packet[1..3], &[0x00, 0x0C]);
        assert_eq!(&packet[3..5], &[0x00, 0x7B]);
        assert_eq!(packet[33], 4);
        assert_eq!(packet[34], 6);
    }

    #[test]
    fn a_value_beyond_either_end_is_sent_as_the_end() {
        let mut values = [None; SoftwareSensor::COUNT];
        values[0] = Some(SoftwareSensorValue::Temperature(Temperature(i16::MIN)));
        values[1] = Some(SoftwareSensorValue::Number(i16::MAX));
        let packet = software_sensor_packet(&values);
        assert_eq!(&packet[1..3], &[0x80, 0x02]);
        assert_eq!(&packet[3..5], &[0x7F, 0xFE]);
    }

    #[test]
    fn builds_the_override_packets_as_recorded() {
        let mut expected = vec![0x0C];
        expected.extend([0x00; 40]);
        expected.extend([0x03, 0xE8].repeat(10));
        expected.extend([0x18, 0x0A]);
        let mut overrides = [Override::NONE; OVERRIDE_CHANNELS];
        assert_eq!(override_packet(&overrides).as_slice(), expected.as_slice());

        overrides[7].input_offset = 100;
        let packet = override_packet(&overrides);
        assert_eq!(&packet[15..17], &[0x00, 0x64]);
        assert_eq!(&packet[61..], &[0x2C, 0x05]);

        overrides[7].output_offset = 100;
        overrides[7].output_scale = 2000;
        let packet = override_packet(&overrides);
        assert_eq!(&packet[35..37], &[0x00, 0x64]);
        assert_eq!(&packet[55..57], &[0x07, 0xD0]);
    }

    #[test]
    fn the_strips_take_the_last_two_scales_as_recorded() {
        let mut overrides = [Override::NONE; OVERRIDE_CHANNELS];
        overrides[8].output_scale = 1235;
        overrides[9].input_offset = 100;
        overrides[9].output_offset = 100;
        let packet = override_packet(&overrides);
        assert_eq!(&packet[57..59], &[0x04, 0xD3]);
        assert_eq!(&packet[19..21], &[0x00, 0x00]);
        assert_eq!(&packet[39..41], &[0x00, 0x00]);
    }

    fn hex_of(packet: &[u8]) -> String {
        packet.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn builds_the_screen_packet_recorded_from_the_windows_software() {
        let controller = LedController::new(6).unwrap();
        let packet = screen_packet(controller, &[[254, 216, 160]; 24]).unwrap();
        assert_eq!(&packet[..4], &[11, 6, 24, 0]);
        assert!(
            packet[4..100]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|slot| *slot == [0, 216, 254, 160])
        );
        assert_eq!(&packet[100..], &[0; 264]);
        assert!(screen_packet(controller, &[[0; 3]; 91]).is_none());
        assert!(screen_packet(controller, &[]).is_none());
    }

    #[test]
    fn builds_the_sound_packets_recorded_from_the_windows_software() {
        let mut levels = [[0u8; 4]; LedController::COUNT];
        assert_eq!(
            hex_of(&sound_packet(&levels)),
            format!("0a{}00aa", "00".repeat(48))
        );
        levels[0][0] = 0xE1;
        assert_eq!(
            hex_of(&sound_packet(&levels)),
            format!("0ae1{}ad67", "00".repeat(47))
        );
        levels = [0xE1, 0xE1, 0, 0xEC, 0xEC, 0, 0xE1, 0, 0, 0, 0, 0].map(|level| [level, 0, 0, 0]);
        let recorded = "0ae1000000e100000000000000ec000000ec00000000000000\
                        e1000000000000000000000000000000000000000000000072ff";
        assert_eq!(hex_of(&sound_packet(&levels)), recorded);

        levels.fill([0; 4]);
        levels[0][0] = 0xff;
        levels[1][3] = 0xff;
        levels[2] = [0, 0, 0xff, 0xe1];
        assert_eq!(
            hex_of(&sound_packet(&levels)),
            format!("0aff000000000000ff0000ffe1{}7b82", "00".repeat(36))
        );
    }

    #[test]
    fn reads_the_recorded_shape_of_a_device_answer() {
        let packet = [
            0x64, 0x30, 0x39, 0x00, 0x2A, 0x03, 0xE8, 0x03, 0xFD, 0x02, 0x00, 0x00,
        ];
        let info = DeviceInfo::parse(&packet).unwrap();
        assert_eq!(info.serial_text(), "12345-00042");
        assert_eq!(info.hardware, 1000);
        assert_eq!(info.firmware, 1021);
        assert_eq!(info.active_profile, 2);
    }
}
