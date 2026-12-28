use coldplate_proto::aquaero4::{Clock, STATUS_REPORT_LEN};

pub const COMPUTER: Clock = Clock {
    weekday: 3,
    hour: 12,
    minute: 46,
    second: 56,
};

pub fn fill(report: &mut [u8; STATUS_REPORT_LEN]) {
    report[0x171..0x175].copy_from_slice(&[12, 34, 56, 3]);
    report[0x117..0x11C].copy_from_slice(&[22, 30, 0, 7, 255]);
    report[0x121..0x126].copy_from_slice(&[7, 15, 0, 8, 10]);
    report[0x12E] = 1;
    report[0x175] = 0;
}
