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
    let checksum = expected_report_checksum(report).expect("a report has an ID and a checksum");
    let end = report.len();
    report[end - 2..].copy_from_slice(&checksum.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_check_value() {
        assert_eq!(crc16_usb(b"123456789"), 0xB4C8);
    }
}
