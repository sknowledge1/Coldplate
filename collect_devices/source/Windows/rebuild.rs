use std::collections::BTreeMap;

use coldplate_proto::hid_descriptor::{ReportKind, report_len};

use crate::record::Kind;

pub(crate) const HID_REPORT: u8 = 0x22;
const PLATFORM: [u8; 16] = [
    0xdf, 0x60, 0xdd, 0xd8, 0x89, 0x45, 0xc7, 0x4c, 0x9c, 0xd2, 0x65, 0x9d, 0x9e, 0x64, 0x8a, 0x9f,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub kind: Kind,
    pub id: u8,
    pub usage: u16,
    pub low: i32,
    pub high: i32,
    pub bits: u16,
    pub count: u16,
    pub flags: u16,
}

pub(crate) fn lengths(items: &[Item]) -> BTreeMap<(Kind, u8), usize> {
    let mut bits = BTreeMap::new();
    for item in items {
        *bits.entry((item.kind, item.id)).or_insert(0) +=
            usize::from(item.bits) * usize::from(item.count);
    }
    bits.into_iter()
        .map(|(report, bits)| (report, bits.div_ceil(8) + 1))
        .collect()
}

pub(crate) fn report_descriptor(page: u16, usage: u16, items: &[Item]) -> Option<Vec<u8>> {
    let mut items = items.to_vec();
    items.sort_by_key(|item| (item.id, item.kind));
    let mut out = vec![0x06];
    out.extend(page.to_le_bytes());
    out.extend([0x09, u8::try_from(usage).ok()?, 0xa1, 0x01]);
    for item in &items {
        out.extend([0x85, item.id]);
        if item.kind != Kind::Feature {
            out.extend([0x15, u8::try_from(item.low).ok()?, 0x26]);
            out.extend(u16::try_from(item.high).ok()?.to_le_bytes());
            out.extend([0x75, u8::try_from(item.bits).ok()?]);
        }
        out.push(0x96);
        out.extend(item.count.to_le_bytes());
        out.extend([0x09, u8::try_from(item.usage).ok()?]);
        let main = match item.kind {
            Kind::Input => 0x80,
            Kind::Output => 0x90,
            Kind::Feature => 0xb0,
        };
        match u8::try_from(item.flags) {
            Ok(flags) => out.extend([main | 1, flags]),
            Err(_) => {
                out.push(main | 2);
                out.extend(item.flags.to_le_bytes());
            }
        }
    }
    out.push(0xc0);
    lengths(&items)
        .into_iter()
        .all(|((kind, id), length)| {
            let kind = match kind {
                Kind::Input => ReportKind::Input,
                Kind::Output => ReportKind::Output,
                Kind::Feature => ReportKind::Feature,
            };
            report_len(&out, kind, id) == Some(length)
        })
        .then_some(out)
}

pub(crate) struct Hid {
    pub interface: u8,
    pub report_descriptor: usize,
}

pub(crate) struct Configuration {
    pub hid: Vec<Hid>,
    pub strings: Vec<u8>,
}

fn parts(mut rest: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = usize::from(*rest.first()?).max(2);
        let (part, next) = rest.split_at_checked(length)?;
        rest = next;
        Some(part)
    })
}

pub(crate) fn configuration(bytes: &[u8]) -> Configuration {
    let mut found = Configuration {
        hid: vec![],
        strings: vec![],
    };
    let mut interface = 0;
    for part in parts(bytes) {
        match *part {
            [_, 2, _, _, _, _, text, ..] => found.strings.push(text),
            [_, 4, number, _, _, _, _, _, text, ..] => {
                interface = number;
                found.strings.push(text);
            }
            [_, 0x21, _, _, _, _, HID_REPORT, low, high, ..] => found.hid.push(Hid {
                interface,
                report_descriptor: usize::from(u16::from_le_bytes([low, high])),
            }),
            _ => {}
        }
    }
    found
}

pub(crate) struct Platform {
    windows: [u8; 4],
    length: usize,
}

pub(crate) fn platform(bos: &[u8]) -> Option<Platform> {
    let windows = |part: &&[u8]| part.get(2) == Some(&5) && part.get(4..20) == Some(&PLATFORM);
    let found = parts(bos.get(5..)?).find(windows)?;
    let [a, b, c, d, low, high, ..] = *found.get(20..)? else {
        return None;
    };
    Some(Platform {
        windows: [a, b, c, d],
        length: usize::from(u16::from_le_bytes([low, high])),
    })
}

pub(crate) fn descriptor_set(platform: &Platform, interface: u8, guid: &str) -> Option<Vec<u8>> {
    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let sized = |kind: u16, head: &[u8], body: &[u8]| -> Option<Vec<u8>> {
        let length = u16::try_from(4 + head.len() + body.len()).ok()?;
        let mut out = length.to_le_bytes().to_vec();
        out.extend(kind.to_le_bytes());
        out.extend(head);
        out.extend(body);
        Some(out)
    };
    let subset = |kind: u16, first: u8, body: Vec<u8>| -> Option<Vec<u8>> {
        let mut out = 8u16.to_le_bytes().to_vec();
        out.extend(kind.to_le_bytes());
        out.extend([first, 0]);
        out.extend(u16::try_from(8 + body.len()).ok()?.to_le_bytes());
        out.extend(body);
        Some(out)
    };
    let name = wide("DeviceInterfaceGUIDs\0");
    let data = wide(&format!("{guid}\0\0"));
    let mut property = 7u16.to_le_bytes().to_vec();
    property.extend(u16::try_from(name.len()).ok()?.to_le_bytes());
    property.extend(name);
    property.extend(u16::try_from(data.len()).ok()?.to_le_bytes());
    let mut body = sized(3, b"WINUSB\0\0", &[0; 8])?;
    body.extend(sized(4, &property, &data)?);
    let body = subset(1, 0, subset(2, interface, body)?)?;
    let mut out = 10u16.to_le_bytes().to_vec();
    out.extend([0, 0]);
    out.extend(platform.windows);
    out.extend(u16::try_from(platform.length).ok()?.to_le_bytes());
    out.extend(body);
    (out.len() == platform.length).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OCTO: &str = "0600ff0901a1018501150026ff007508964601090181028502150026ff00750896\
        0a00090191028503965e060900b20201850896f4030900b20201c0";
    const HIGH_FLOW: &str = "0600ff0901a1018501150026ff00750896a300090181028502150026ff00750896\
        0a0009019102850396a9020900b2020185089604030900b20201850c9600040900b20201c0";
    const VISION: &str = "0600ff0901a1018501150026ff007508960f01090181028502150026ff00750896\
        0a0009019102850396dc030900b202018504150026ff0075089632000901910285059603040900b2020185\
        07960b000900b20201850896120c0900b202018509968c000900b20201850a9646000900b20201c0";
    const CONFIGURATION: &str = "090241000201040101080b0001ff0000020904000002ff0000020705810240000007\
        050202400000090401000103000005092111010001223c0007058303400005";
    const BOS: &str = "050f2100011c100500df60ddd88945c74c9cd2659d9e648a9f00000306b2000700";
    const SET: &str = "0a00000000000306b200080001000000a800080002000000a0001400030057494e55534200\
        0000000000000000008400040007002a0044006500760069006300650049006e00740065007200660061006300\
        650047005500490044007300000050007b00390039006300340062006200620030002d00650039003200350\
        02d0034003300390037002d0061006600650065002d003900380031006300640030003700300032003100360\
        036007d0000000000";

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex
            .bytes()
            .filter(u8::is_ascii_hexdigit)
            .map(|digit| char::from(digit).to_digit(16).unwrap() as u8)
            .collect();
        digits
            .chunks(2)
            .map(|pair| pair[0] << 4 | pair[1])
            .collect()
    }

    fn item(kind: Kind, id: u8, length: u16) -> Item {
        let feature = kind == Kind::Feature;
        Item {
            kind,
            id,
            usage: u16::from(!feature),
            low: 0,
            high: 255,
            bits: 8,
            count: length - 1,
            flags: if feature { 0x102 } else { 2 },
        }
    }

    #[test]
    fn a_report_table_gives_back_the_recorded_descriptors() {
        use Kind::{Feature, Input, Output};
        for (recorded, table) in [
            (
                OCTO,
                vec![
                    (Feature, 8, 1013),
                    (Input, 1, 327),
                    (Output, 2, 11),
                    (Feature, 3, 1631),
                ],
            ),
            (
                HIGH_FLOW,
                vec![
                    (Input, 1, 164),
                    (Output, 2, 11),
                    (Feature, 3, 682),
                    (Feature, 8, 773),
                    (Feature, 12, 1025),
                ],
            ),
            (
                VISION,
                vec![
                    (Input, 1, 272),
                    (Output, 2, 11),
                    (Feature, 3, 989),
                    (Output, 4, 51),
                    (Feature, 5, 1028),
                    (Feature, 7, 12),
                    (Feature, 8, 3091),
                    (Feature, 9, 141),
                    (Feature, 10, 71),
                ],
            ),
        ] {
            let items: Vec<_> = table
                .into_iter()
                .map(|(kind, id, length)| item(kind, id, length))
                .collect();
            assert_eq!(report_descriptor(0xff00, 1, &items), Some(bytes(recorded)));
        }
    }

    #[test]
    fn the_configuration_names_the_descriptor_length_and_strings() {
        let found = configuration(&bytes(CONFIGURATION));
        assert_eq!(found.hid.len(), 1);
        assert_eq!(
            (found.hid[0].interface, found.hid[0].report_descriptor),
            (1, 60)
        );
        assert_eq!(found.strings, [4, 2, 5]);
        assert!(configuration(&[9, 2, 65]).hid.is_empty());
    }

    #[test]
    fn the_interface_guid_gives_back_the_recorded_set() {
        let platform = platform(&bytes(BOS)).unwrap();
        let guid = "{99c4bbb0-e925-4397-afee-981cd0702166}";
        assert_eq!(descriptor_set(&platform, 0, guid), Some(bytes(SET)));
        assert_eq!(descriptor_set(&platform, 0, "{99c4bbb0}"), None);
    }
}
