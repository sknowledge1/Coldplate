pub fn crc16_usb(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF
}

pub fn expected_report_checksum(report: &[u8]) -> Option<u16> {
    let body = report.get(1..report.len().checked_sub(2)?)?;
    Some(crc16_usb(body))
}

pub fn report_checksum_is_valid(report: &[u8]) -> bool {
    let Some(expected) = expected_report_checksum(report) else {
        return false;
    };
    let stored = u16::from_be_bytes([report[report.len() - 2], report[report.len() - 1]]);
    stored == expected
}

pub fn seal_report(report: &mut [u8]) {
    if let Some(checksum) = expected_report_checksum(report)
        && let Some(end) = report.last_chunk_mut()
    {
        *end = checksum.to_be_bytes();
    }
}

#[cfg(test)]
#[track_caller]
pub(crate) fn assert_report(actual: &[u8], expected: &[u8], setting: impl std::fmt::Display) {
    assert_eq!(actual.len(), expected.len(), "{setting}");
    if let Some(at) = actual.iter().zip(expected).position(|(a, b)| a != b) {
        panic!(
            "{setting} at {at:#05x}: expected {:#04x}, got {:#04x}",
            expected[at], actual[at]
        );
    }
}
