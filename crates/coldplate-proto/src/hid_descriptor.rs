#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    Input,
    Output,
    Feature,
}

pub fn report_len(descriptor: &[u8], kind: ReportKind, report_id: u8) -> Option<usize> {
    let mut id = None;
    let mut size = 0usize;
    let mut count = 0usize;
    let mut bits = 0usize;
    let mut at = 0;
    while at < descriptor.len() {
        let prefix = descriptor[at];
        // A long item, push or pop is not followed; giving no length makes callers refuse to write.
        if prefix == 0xfe || prefix & 0xfc == 0xa4 || prefix & 0xfc == 0xb4 {
            return None;
        }
        let len = [0, 1, 2, 4][usize::from(prefix & 0x03)];
        let data = descriptor.get(at + 1..at + 1 + len)?;
        let value = data
            .iter()
            .rev()
            .fold(0usize, |value, &byte| value << 8 | usize::from(byte));
        let main = match prefix & 0xfc {
            0x80 => Some(ReportKind::Input),
            0x90 => Some(ReportKind::Output),
            0xb0 => Some(ReportKind::Feature),
            0x84 => {
                id = Some(u8::try_from(value).ok()?);
                None
            }
            0x74 => {
                size = value;
                None
            }
            0x94 => {
                count = value;
                None
            }
            _ => None,
        };
        if main == Some(kind) && id == Some(report_id) {
            bits = bits.checked_add(size.checked_mul(count)?)?;
        }
        at += 1 + len;
    }
    (bits > 0).then(|| bits.div_ceil(8) + 1)
}
