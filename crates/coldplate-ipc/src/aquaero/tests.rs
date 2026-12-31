use super::*;
use coldplate_proto::aquaero::SETTINGS_REPORT_ID;
use coldplate_proto::aquaero::SETTINGS_REPORT_LEN;

pub(super) fn curve_report() -> [u8; SETTINGS_REPORT_LEN] {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    for index in 0..12 {
        let start = 0x21C + index * 20;
        report[start..start + 2].fill(0xff);
    }
    report[0x21c..0x21e].copy_from_slice(&0x0058u16.to_be_bytes());
    report[0x212..0x214].copy_from_slice(&10_000u16.to_be_bytes());
    report[0x61c..0x620].copy_from_slice(&[0, 7, 0x07, 0xd0]);
    for i in 0..16 {
        let t = 0x620 + 2 * i;
        report[t..t + 2].copy_from_slice(&(2000 + 200 * i as u16).to_be_bytes());
        report[t + 32..t + 34].copy_from_slice(&(600 * i as u16).to_be_bytes());
    }
    report
}
