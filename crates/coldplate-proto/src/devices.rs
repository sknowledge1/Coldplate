use crate::catalogue;
use coldplate_i18n::{tr_later, trf};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub use catalogue::aquaduct_ii_iii::USB_PRODUCT_ID as AQUADUCT_II_III;
pub use catalogue::aquaduct_iv_v::USB_PRODUCT_ID as AQUADUCT_IV_V;
pub use catalogue::aquaero_4::USB_PRODUCT_ID as AQUAERO_4;
pub use catalogue::tubemeter::USB_PRODUCT_ID as TUBEMETER;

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

pub const KNOWN: [Known; 18] = [
    known(
        catalogue::aquaero::USB_PRODUCT_ID,
        catalogue::aquaero::NAME,
        // i18n: a kind of device
        tr_later("fan controller"),
    ),
    known(
        catalogue::aquaduct_iv_v::USB_PRODUCT_ID,
        catalogue::aquaduct_iv_v::NAME,
        // i18n: a kind of device, an external water cooling system
        tr_later("cooling system"),
    ),
    known(
        catalogue::high_flow_usb::USB_PRODUCT_ID,
        catalogue::high_flow_usb::NAME,
        // i18n: a kind of device
        tr_later("flow sensor"),
    ),
    known(
        catalogue::farbwerk_usb::USB_PRODUCT_ID,
        catalogue::farbwerk_usb::NAME,
        // i18n: a kind of device
        tr_later("RGB controller"),
    ),
    known(
        catalogue::aquastream_ultimate::USB_PRODUCT_ID,
        catalogue::aquastream_ultimate::NAME,
        // i18n: a kind of device
        tr_later("pump"),
    ),
    known(
        catalogue::vision::USB_PRODUCT_ID,
        catalogue::vision::NAME,
        // i18n: a kind of device: a small screen that shows temperatures and other readings
        tr_later("display"),
    ),
    known(
        catalogue::quadro::USB_PRODUCT_ID,
        catalogue::quadro::NAME,
        tr_later("fan controller"),
    ),
    known(
        catalogue::d5_next::USB_PRODUCT_ID,
        catalogue::d5_next::NAME,
        tr_later("pump"),
    ),
    known(
        catalogue::farbwerk_360::USB_PRODUCT_ID,
        catalogue::farbwerk_360::NAME,
        tr_later("RGB controller"),
    ),
    Known {
        product_id: catalogue::octo::USB_PRODUCT_ID,
        name: catalogue::octo::NAME,
        kind: tr_later("fan controller"),
        support: Support::Full,
    },
    known(
        catalogue::high_flow_next::USB_PRODUCT_ID,
        catalogue::high_flow_next::NAME,
        tr_later("flow sensor"),
    ),
    known(
        catalogue::leakshield::USB_PRODUCT_ID,
        catalogue::leakshield::NAME,
        // i18n: a kind of device
        tr_later("leak protection"),
    ),
    known(
        catalogue::ampinel::USB_PRODUCT_ID,
        catalogue::ampinel::NAME,
        // i18n: a device that measures the power drawn by a graphics card
        tr_later("power monitor"),
    ),
    known(
        catalogue::aquaero_4::USB_PRODUCT_ID,
        catalogue::aquaero_4::NAME,
        tr_later("fan controller"),
    ),
    known(
        catalogue::tubemeter::USB_PRODUCT_ID,
        catalogue::tubemeter::NAME,
        // i18n: a kind of device, a sensor for the amount of coolant in a reservoir
        tr_later("fill level sensor"),
    ),
    known(
        catalogue::aquastream_xt::USB_PRODUCT_ID,
        catalogue::aquastream_xt::NAME,
        tr_later("pump"),
    ),
    known(
        catalogue::aquaduct_ii_iii::USB_PRODUCT_ID,
        catalogue::aquaduct_ii_iii::NAME,
        tr_later("cooling system"),
    ),
    known(
        catalogue::poweradjust_3::USB_PRODUCT_ID,
        catalogue::poweradjust_3::NAME,
        tr_later("fan controller"),
    ),
];

pub fn valid_serial(serial: &str) -> bool {
    !matches!(serial, "00000-00000" | "65535-65535")
        && serial.split_once('-').is_some_and(|(a, b)| {
            [a, b].iter().all(|half| {
                half.len() == 5
                    && half.bytes().all(|c| c.is_ascii_digit())
                    && half.parse::<u16>().is_ok()
            })
        })
}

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

fn without_maker(carried: &str) -> &str {
    let text = carried.trim();
    for maker in [
        "Aqua Computer GmbH & Co. KG",
        "aqua computer",
        "aquacomputer",
    ] {
        if let Some((prefix, rest)) = text.split_at_checked(maker.len())
            && prefix.eq_ignore_ascii_case(maker)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return rest.trim_start();
        }
    }
    text
}

pub fn legacy(product_id: u16, carried: &str) -> Option<Known> {
    match product_id {
        AQUAERO_4 | AQUADUCT_II_III | AQUADUCT_IV_V | TUBEMETER => lookup(product_id).copied(),
        _ if lookup(product_id).is_none() => {
            let name = without_maker(carried);
            ["multiswitch", "multiswitch LT", "multiswitch 1.41"]
                .iter()
                .any(|label| name.eq_ignore_ascii_case(label))
                // i18n: a kind of device, a controller with several switching outputs
                .then(|| known(product_id, "multiswitch", tr_later("switch controller")))
        }
        _ => None,
    }
}

fn known_name(product_id: u16, carried: &str) -> Option<String> {
    if let Some(device) = legacy(product_id, carried) {
        let name = without_maker(carried);
        if name.is_empty()
            || name.eq_ignore_ascii_case("aquaero")
            || name.eq_ignore_ascii_case("aquaduct")
            || name.eq_ignore_ascii_case(&format!("HID {USB_VENDOR_ID:04x}:{product_id:04x}"))
        {
            return Some(device.name.to_owned());
        }
        return Some(name.to_owned());
    }
    const MAKER: &str = "Aqua Computer GmbH & Co. KG";
    let own = carried
        .trim()
        .strip_prefix(MAKER)
        .unwrap_or(carried.trim())
        .trim();
    if product_id == crate::ampinel::USB_PRODUCT_ID && own.eq_ignore_ascii_case("HID 0c70:f015") {
        return Some("AMPINEL".to_owned());
    }
    if !own.is_empty() {
        return Some(own.to_string());
    }
    lookup(product_id).map(|known| known.name.to_string())
}
