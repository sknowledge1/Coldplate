use coldplate_proto::aquaero4::STATUS_REPORT_LEN;

pub fn fill(report: &mut [u8; STATUS_REPORT_LEN]) {
    let mut word = |at, value: u16| report[at..at + 2].copy_from_slice(&value.to_be_bytes());
    word(0x0A1, 350);
    word(0x0A3, 310);
    word(0x0A9, 420);
    word(0x0D4, 500);
    word(0x114, 0x8030);
    word(0x1D8, 0x0010);
    report[0x116] = 10;
    report[0x12D] = 8;
    report[0x1DB..0x1E1].copy_from_slice(&[0, 32, 0, 8, 42, 1]);
    report[0x1E1..0x1E7].copy_from_slice(&[0, 16, 1, 12, 34, 3]);
}
