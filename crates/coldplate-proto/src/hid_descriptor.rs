#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    Input,
    Output,
    Feature,
}

pub fn report_len(descriptor: &[u8], kind: ReportKind, report_id: u8) -> Option<usize> {
    report_bits(descriptor, kind, report_id).map(|bits| bits.div_ceil(8) + 1)
}

pub(crate) fn report_bits(descriptor: &[u8], kind: ReportKind, report_id: u8) -> Option<usize> {
    let mut id = None;
    let mut size = 0usize;
    let mut count = 0usize;
    let mut bits = 0usize;
    let mut at = 0;
    while at < descriptor.len() {
        let prefix = descriptor[at];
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
    (bits > 0).then_some(bits)
}

pub fn applications(descriptor: &[u8]) -> (Vec<(u16, u16)>, Option<usize>) {
    read_applications(descriptor, false)
}

pub(crate) fn single_application(descriptor: &[u8], page: u16, usage: u16) -> bool {
    let (found, error) = read_applications(descriptor, true);
    error.is_none() && found == [(page, usage)]
}

fn read_applications(descriptor: &[u8], single: bool) -> (Vec<(u16, u16)>, Option<usize>) {
    let mut found = Vec::new();
    let mut page = 0u16;
    let mut usage: Option<(Option<u16>, u16)> = None;
    let mut depth = 0usize;
    let mut at = 0;
    while at < descriptor.len() {
        let prefix = descriptor[at];
        if prefix == 0xfe || prefix & 0xfc == 0xa4 || prefix & 0xfc == 0xb4 {
            break;
        }
        let len = [0, 1, 2, 4][usize::from(prefix & 0x03)];
        let Some(data) = descriptor.get(at + 1..at + 1 + len) else {
            break;
        };
        let value = data
            .iter()
            .rev()
            .fold(0u32, |value, &byte| value << 8 | u32::from(byte));
        let low = u16::try_from(value & 0xffff).unwrap_or_default();
        match prefix & 0xfc {
            0x04 => page = low,
            0x08 if usage.is_none() => {
                let extended = (len == 4).then(|| u16::try_from(value >> 16).unwrap_or_default());
                usage = Some((extended, low));
            }
            0xa0 if single && (depth != 0 || !found.is_empty() || value != 1) => break,
            0x80 | 0x90 | 0xb0 | 0xc0 if single && depth == 0 => break,
            0xa0 => {
                if depth == 0
                    && value == 0x01
                    && let Some((extended, usage)) = usage
                {
                    found.push((extended.unwrap_or(page), usage));
                }
                depth += 1;
            }
            0xc0 => depth = depth.saturating_sub(1),
            _ => {}
        }
        if matches!(prefix & 0xfc, 0x80 | 0x90 | 0xa0 | 0xb0 | 0xc0) {
            usage = None;
        }
        at += 1 + len;
    }
    (
        found,
        (at < descriptor.len() || (single && depth != 0)).then_some(at),
    )
}
