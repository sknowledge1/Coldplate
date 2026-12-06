use coldplate_i18n::{tr_later, trf};

pub const USB_VENDOR_ID: u16 = 0x0c70;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Full,
    Recognised,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub product_id: u16,
    pub name: &'static str,
    pub kind: &'static str,
    pub support: Support,
}

const fn known(product_id: u16, name: &'static str, kind: &'static str) -> Known {
    Known {
        product_id,
        name,
        kind,
        support: Support::Recognised,
    }
}

pub const KNOWN: [Known; 14] = [
    // i18n: a kind of device
    known(0xf001, "aquaero", tr_later("fan controller")),
    // i18n: a kind of device
    known(0xf003, "high flow USB / MPS", tr_later("flow sensor")),
    // i18n: a kind of device
    known(0xf00a, "farbwerk", tr_later("RGB controller")),
    // i18n: a kind of device
    known(0xf00b, "aquastream ULTIMATE", tr_later("pump")),
    // i18n: a kind of device: a small screen that shows temperatures and other readings
    known(0xf00c, "VISION", tr_later("display")),
    known(0xf00d, "QUADRO", tr_later("fan controller")),
    known(0xf00e, "D5 NEXT", tr_later("pump")),
    known(0xf010, "farbwerk 360", tr_later("RGB controller")),
    Known {
        product_id: 0xf011,
        name: "OCTO",
        kind: tr_later("fan controller"),
        support: Support::Full,
    },
    known(0xf012, "high flow NEXT", tr_later("flow sensor")),
    // i18n: a kind of device
    known(0xf014, "LEAKSHIELD", tr_later("leak protection")),
    known(0xf0b0, "aquaero 4", tr_later("fan controller")),
    known(0xf0b6, "aquastream XT", tr_later("pump")),
    known(0xf0bd, "poweradjust 3", tr_later("fan controller")),
];

pub fn lookup(product_id: u16) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.product_id == product_id)
}

pub fn display_name(product_id: u16, carried: &str) -> String {
    known_name(product_id, carried).unwrap_or_else(|| format!("Device {product_id:04x}"))
}

pub fn shown_name(product_id: u16, carried: &str) -> String {
    known_name(product_id, carried).unwrap_or_else(|| {
        // i18n: a device whose name is not known; {0} is its USB product ID
        trf("Device {0}", &[&format!("{product_id:04x}")])
    })
}

fn known_name(product_id: u16, carried: &str) -> Option<String> {
    const MAKER: &str = "Aqua Computer GmbH & Co. KG";
    let own = carried
        .trim()
        .strip_prefix(MAKER)
        .unwrap_or(carried.trim())
        .trim();
    if !own.is_empty() {
        return Some(own.to_string());
    }
    lookup(product_id).map(|known| known.name.to_string())
}
