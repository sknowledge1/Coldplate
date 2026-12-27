use coldplate_proto::aquaero4::STATUS_REPORT_LEN;

const KEEPS_LEAST_POWER: u16 = 1 << 7;
const LINEAR: u16 = 0;
const PROGRESSIVE: u16 = 1 << 4;
const TARGET: u16 = 1 << 5;
const FIXED_POWER: u16 = 0b11;

const MODES: [u16; 4] = [LINEAR | KEEPS_LEAST_POWER, TARGET, PROGRESSIVE, FIXED_POWER];
const FOLLOWED: [u8; 4] = [0x10, 0xF3, 0xF4, 0xFF];

pub fn fill(report: &mut [u8; STATUS_REPORT_LEN]) {
    let mut put = |at: usize, bytes: &[u8]| report[at..at + bytes.len()].copy_from_slice(bytes);
    put(0x0BA, &FOLLOWED);
    for (n, mode) in MODES.iter().enumerate() {
        put(0x0CA + 2 * n, &mode.to_be_bytes());
    }
    for n in 0..6 {
        put(0x0DE + 2 * n, &300u16.to_be_bytes());
        put(0x0EA + 2 * n, &450u16.to_be_bytes());
        put(0x0F6 + n, &[10]);
        put(0x0FC + 2 * n, &300u16.to_be_bytes());
        put(0x108 + n, &[3]);
        put(0x10E + n, &[2]);
    }
    put(0x0DE, &280u16.to_be_bytes());
    put(0x0EA, &400u16.to_be_bytes());
    put(0x0FC + 2 * 3, &260u16.to_be_bytes());
}
