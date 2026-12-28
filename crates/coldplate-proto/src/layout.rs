use std::fmt;

use coldplate_i18n::trf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    U8(usize),
    U16(usize),
    I16(usize),
    Bit8 {
        offset: usize,
        mask: u8,
        inverted: bool,
    },
    Bit16 {
        offset: usize,
        mask: u16,
        inverted: bool,
    },
}

impl Layout {
    pub(crate) const fn bit(offset: usize, mask: u8) -> Self {
        Self::Bit8 {
            offset,
            mask,
            inverted: false,
        }
    }

    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Self::U8(offset) | Self::Bit8 { offset, .. } => (offset, 1),
            Self::U16(offset) | Self::I16(offset) | Self::Bit16 { offset, .. } => (offset, 2),
        }
    }

    pub(crate) fn shift(mut self, by: usize) -> Self {
        match &mut self {
            Self::U8(offset)
            | Self::U16(offset)
            | Self::I16(offset)
            | Self::Bit8 { offset, .. }
            | Self::Bit16 { offset, .. } => *offset += by,
        }
        self
    }

    pub(crate) fn read(self, report: &[u8]) -> i32 {
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        match self {
            Self::U8(offset) => i32::from(report[offset]),
            Self::U16(offset) => i32::from(word(offset)),
            Self::I16(offset) => i32::from(word(offset) as i16),
            Self::Bit8 {
                offset,
                mask,
                inverted,
            } => i32::from((report[offset] & mask != 0) != inverted),
            Self::Bit16 {
                offset,
                mask,
                inverted,
            } => i32::from((word(offset) & mask != 0) != inverted),
        }
    }

    pub(crate) fn write(self, report: &mut [u8], value: i32) {
        let (start, len) = self.span();
        let field = &mut report[start..start + len];
        match self {
            Self::U8(_) => field[0] = value as u8,
            Self::U16(_) | Self::I16(_) => field.copy_from_slice(&(value as u16).to_be_bytes()),
            Self::Bit8 { inverted, .. } | Self::Bit16 { inverted, .. } => {
                let on = (value != 0) != inverted;
                for (byte, mask) in field.iter_mut().zip(self.mask()) {
                    *byte = if on { *byte | mask } else { *byte & !mask };
                }
            }
        }
    }

    fn mask(self) -> [u8; 2] {
        match self {
            Self::Bit8 { mask, .. } => [mask, 0],
            Self::Bit16 { mask, .. } => mask.to_be_bytes(),
            Self::U8(_) | Self::U16(_) | Self::I16(_) => [0xFF; 2],
        }
    }

    fn mark(self, known: &mut [u8]) {
        let (start, len) = self.span();
        for (byte, mask) in known[start..start + len].iter_mut().zip(self.mask()) {
            *byte |= mask;
        }
    }
}

pub(crate) fn unexplained_differences(
    report: &[u8],
    other: &[u8],
    layouts: impl IntoIterator<Item = Layout>,
) -> Vec<usize> {
    let mut known = vec![0u8; report.len()];
    for layout in layouts {
        layout.mark(&mut known);
    }
    (0..report.len() - 2)
        .filter(|&offset| (report[offset] ^ other[offset]) & !known[offset] != 0)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference<S> {
    pub setting: S,
    pub from: i32,
    pub to: i32,
}

pub(crate) fn differences<S: Copy>(
    settings: impl IntoIterator<Item = S>,
    from: impl Fn(S) -> i32,
    to: impl Fn(S) -> i32,
) -> Vec<Difference<S>> {
    settings
        .into_iter()
        .map(|setting| Difference {
            setting,
            from: from(setting),
            to: to(setting),
        })
        .filter(|change| change.from != change.to)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueError<S> {
    pub setting: S,
    pub value: i32,
}

impl<S: fmt::Display> fmt::Display for ValueError<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i18n: {0} is the name of a setting, such as fan1.power; {1} a number
        f.write_str(&trf(
            "{0} cannot be set to {1}",
            &[&self.setting, &self.value],
        ))
    }
}

impl<S: fmt::Debug + fmt::Display> std::error::Error for ValueError<S> {}
