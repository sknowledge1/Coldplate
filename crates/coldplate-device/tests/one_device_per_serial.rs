use std::fs;
use std::path::PathBuf;

use coldplate_device::ampinel::Ampinel;
use coldplate_device::aquastream::Aquastream;
use coldplate_device::d5next::D5Next;
use coldplate_device::farbwerk_usb::FarbwerkUsb;
use coldplate_device::farbwerk360::Farbwerk360;
use coldplate_device::hidraw::Found;
use coldplate_device::highflow::HighFlow;
use coldplate_device::leakshield::LeakShield;
use coldplate_proto::{
    ampinel, aquastream, d5next, farbwerk_usb, farbwerk360, highflow, leakshield,
};

type Select = for<'a> fn(&'a [Found], Option<&str>) -> Result<&'a Found, String>;

struct Model {
    name: &'static str,
    product_id: u16,
    select: Select,
    works_without_a_serial: bool,
}

const MODELS: [Model; 7] = [
    Model {
        name: "high flow NEXT",
        product_id: highflow::USB_PRODUCT_ID,
        select: HighFlow::select,
        works_without_a_serial: true,
    },
    Model {
        name: "farbwerk 360",
        product_id: farbwerk360::USB_PRODUCT_ID,
        select: Farbwerk360::select,
        works_without_a_serial: true,
    },
    Model {
        name: "D5 NEXT",
        product_id: d5next::USB_PRODUCT_ID,
        select: D5Next::select,
        works_without_a_serial: true,
    },
    Model {
        name: "LEAKSHIELD",
        product_id: leakshield::USB_PRODUCT_ID,
        select: LeakShield::select,
        works_without_a_serial: true,
    },
    Model {
        name: "aquastream ULTIMATE",
        product_id: aquastream::USB_PRODUCT_ID,
        select: Aquastream::select,
        works_without_a_serial: false,
    },
    Model {
        name: "farbwerk",
        product_id: farbwerk_usb::USB_PRODUCT_ID,
        select: FarbwerkUsb::select,
        works_without_a_serial: false,
    },
    Model {
        name: "AMPINEL",
        product_id: ampinel::USB_PRODUCT_ID,
        select: Ampinel::select,
        works_without_a_serial: false,
    },
];

const A: &str = "10000-00001";
const B: &str = "10000-00002";
const C: &str = "10000-00003";
const KEYBOARD: &str = "01";
const STATUS: &str = "00";

fn status_descriptor() -> Vec<u8> {
    let count = u16::try_from(ampinel::STATUS_REPORT_LEN - 1).unwrap();
    let [low, high] = count.to_le_bytes();
    let head = [0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x75, 0x08];
    let id = [0x85, ampinel::STATUS_REPORT_ID];
    [&head[..], &id, &[0x96, low, high, 0x81, 0x02, 0xc0]].concat()
}

struct Usb(PathBuf);

impl Usb {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn node(&self, model: &Model, port: &str, number: u8, protocol: &str, serial: &str) -> Found {
        let usb_interface = format!("{port}:1.{number}");
        let hid = self
            .0
            .join(&usb_interface)
            .join(format!("0003:0C70:{:04X}.0001", model.product_id));
        fs::create_dir_all(&hid).unwrap();
        fs::write(hid.with_file_name("bInterfaceProtocol"), protocol).unwrap();
        fs::write(hid.join("report_descriptor"), status_descriptor()).unwrap();
        Found {
            product_id: model.product_id,
            name: model.name.into(),
            serial: serial.into(),
            driver: String::new(),
            node: Some(format!("/dev/hidraw-{usb_interface}").into()),
            hid,
            usb_interface,
        }
    }

    fn device(&self, model: &Model, port: &str, serial: &str) -> Found {
        let number = if model.product_id == ampinel::USB_PRODUCT_ID {
            ampinel::USB_INTERFACE
        } else {
            1
        };
        self.node(model, port, number, STATUS, serial)
    }
}

impl Drop for Usb {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Model {
    fn finds(&self, nodes: &[Found], serial: Option<&str>, expected: &Found) {
        assert_eq!(
            (self.select)(nodes, serial),
            Ok(expected),
            "{} with {serial:?}",
            self.name
        );
    }

    fn refuses(&self, nodes: &[Found], serial: Option<&str>) -> String {
        match (self.select)(nodes, serial) {
            Err(reason) => reason,
            Ok(selected) => panic!("{} with {serial:?}: {selected:?}", self.name),
        }
    }
}

#[test]
fn a_serial_number_finds_its_own_device_and_no_other() {
    let usb = Usb::new("own-serial");
    for model in &MODELS {
        let nodes = [usb.device(model, "1-1", A), usb.device(model, "1-2", B)];
        model.finds(&nodes, Some(A), &nodes[0]);
        model.finds(&nodes, Some(B), &nodes[1]);
        model.refuses(&nodes, Some(C));
        model.refuses(&nodes, Some(""));
        model.refuses(&nodes, None);
        model.finds(&nodes[1..], None, &nodes[1]);
    }
}

#[test]
fn two_devices_with_one_serial_number_are_both_refused() {
    let usb = Usb::new("equal-serials");
    for model in &MODELS {
        let nodes = [
            usb.device(model, "1-1", A),
            usb.device(model, "1-2", A),
            usb.device(model, "1-3", B),
        ];
        assert!(model.refuses(&nodes, Some(A)).contains("unique"));
        assert!(model.refuses(&nodes, None).contains("--serial NUMBER"));
        model.refuses(&nodes[..2], None);
        model.finds(&nodes, Some(B), &nodes[2]);
    }
}

#[test]
fn an_empty_serial_number_selects_nothing() {
    let usb = Usb::new("empty-serial");
    for model in &MODELS {
        let nodes = [usb.device(model, "1-1", ""), usb.device(model, "1-2", A)];
        model.refuses(&nodes, Some(""));
        model.refuses(&nodes[..1], Some(""));
        model.refuses(&nodes[1..], Some(""));
        model.refuses(&nodes[..1], Some(A));
        model.refuses(&nodes, None);
        model.finds(&nodes, Some(A), &nodes[1]);
        if model.works_without_a_serial {
            model.finds(&nodes[..1], None, &nodes[0]);
        } else {
            model.refuses(&nodes[..1], None);
            let zero = [usb.device(model, "1-3", "00000-00000")];
            model.refuses(&zero, None);
            model.refuses(&zero, Some("00000-00000"));
        }
    }
}

#[test]
fn nothing_is_selected_without_a_device_of_the_model() {
    let usb = Usb::new("no-device");
    for (model, other) in MODELS.iter().zip(MODELS.iter().cycle().skip(1)) {
        for nodes in [vec![], vec![usb.device(other, "1-1", A)]] {
            model.refuses(&nodes, None);
            model.refuses(&nodes, Some(A));
        }
    }
}

#[test]
fn a_second_status_interface_on_one_device_is_refused() {
    let usb = Usb::new("second-interface");
    for model in &MODELS {
        let second = usb.node(model, "1-1", 2, STATUS, A);
        let nodes = [usb.device(model, "1-1", A), second];
        if model.product_id == ampinel::USB_PRODUCT_ID {
            model.finds(&nodes, Some(A), &nodes[0]);
        } else {
            model.refuses(&nodes, Some(A));
            model.refuses(&nodes, None);
        }
    }
}

#[test]
fn a_keyboard_interface_is_never_the_device() {
    let usb = Usb::new("keyboard");
    for model in &MODELS {
        let keyboard = usb.node(model, "1-1", 0, KEYBOARD, A);
        let nodes = [keyboard, usb.device(model, "1-1", A)];
        model.finds(&nodes, Some(A), &nodes[1]);
        model.finds(&nodes, None, &nodes[1]);
        model.refuses(&nodes[..1], Some(A));
        if model.product_id != ampinel::USB_PRODUCT_ID {
            let twin = usb.node(model, "1-2", 0, KEYBOARD, A);
            model.refuses(&[nodes[1].clone(), twin], Some(A));
        }
        let other = usb.node(model, "1-3", 1, "03", B);
        if model.product_id == leakshield::USB_PRODUCT_ID {
            model.refuses(&[other], Some(B));
        }
    }
}
