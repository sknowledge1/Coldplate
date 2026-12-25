use aws_lc_rs::digest::{SHA256, digest};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HostSensorInfo, Unit, hex};
use coldplate_proto::{aquaero, quadro};

#[derive(Clone)]
pub struct SpeedInput {
    pub id: String,
    pub key: String,
    pub(crate) shared: Option<String>,
    pub rpm: Option<u32>,
}

impl SpeedInput {
    pub fn new(id: String, rpm: Option<u32>) -> Self {
        Self {
            key: id.clone(),
            shared: None,
            id,
            rpm: rpm.filter(|rpm| (1..u32::from(u16::MAX)).contains(rpm)),
        }
    }

    pub fn aquaero(serial: &str, slot: &str, rpm: Option<u32>, shared: bool) -> Self {
        let id = serial_id(serial);
        let mut speed = Self::new(format!("host/aquaero-usb/{id}/{slot}"), rpm);
        speed.key = format!("host/aquaero/{id}/{slot}");
        speed.shared = shared.then(|| format!("host/aquaero/{slot}"));
        speed
    }
}

pub(crate) fn serial_id(serial: &str) -> String {
    hex::encode(&digest(&SHA256, serial.as_bytes()).as_ref()[..8])
}

pub struct Source {
    pub name: String,
    pub prefix: String,
    pub folder: String,
}

impl Source {
    fn new(prefix: String, name: &str) -> Self {
        Self {
            prefix,
            name: name.to_owned(),
            // i18n: a folder of values; {0} is a device name, such as aquaero or QUADRO
            folder: trf("{0}, read by Coldplate", &[&name]),
        }
    }

    pub fn aquaero() -> Self {
        Self::new("aquaero/".into(), "aquaero")
    }

    pub fn aquaero_usb(serial: &str, model: &str) -> Self {
        let id = serial_id(serial);
        Self::new(
            format!("aquaero-usb/{id}/"),
            &format!("{model} {}", &id[..6]),
        )
    }

    pub fn aquaero4(serial: &str) -> Self {
        Self::new(
            format!("aquaero4/{}/", serial_id(serial)),
            &format!("aquaero 4 {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn aquastream(serial: &str) -> Self {
        Self::new(
            format!("aquastreamultimate/{}/", serial_id(serial)),
            &format!(
                "aquastream ULTIMATE {:08x}",
                coldplate_ipc::short_hash(serial)
            ),
        )
    }

    pub fn aquastream_xt(serial: &str) -> Self {
        Self::new(
            format!("aquastreamxt/{}/", serial_id(serial)),
            &format!("aquastream XT {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn d5next(serial: &str) -> Self {
        Self::new(
            format!("d5next/{}/", serial_id(serial)),
            &format!("D5 NEXT {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn farbwerk360(serial: &str) -> Self {
        Self::new(
            format!("farbwerk360/{}/", serial_id(serial)),
            &format!("farbwerk 360 {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn ampinel(serial: &str) -> Self {
        Self::new(
            format!("ampinel/{}/", serial_id(serial)),
            &format!("AMPINEL {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn farbwerk_usb(serial: &str) -> Self {
        Self::new(
            format!("farbwerk-usb/{}/", serial_id(serial)),
            &format!("farbwerk {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn highflow_next(serial: &str) -> Self {
        Self::new(
            format!("highflow-next/{}/", serial_id(serial)),
            &format!("high flow NEXT {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn highflow_usb(serial: &str) -> Self {
        Self::new(
            format!("highflow-usb/{}/", serial_id(serial)),
            // i18n: {0} is a short code identifying one high flow USB or mps flow meter.
            &trf(
                "Flow meter {0}",
                &[&format!("{:08x}", coldplate_ipc::short_hash(serial))],
            ),
        )
    }

    pub fn leakshield(serial: &str) -> Self {
        let id = serial_id(serial);
        Self::new(
            format!("leakshield/{id}/"),
            &format!("LEAKSHIELD {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn poweradjust3(serial: &str) -> Self {
        Self::new(
            format!("poweradjust3/{}/", serial_id(serial)),
            &format!("poweradjust 3 {:08x}", coldplate_ipc::short_hash(serial)),
        )
    }

    pub fn quadro(serial: &str) -> Self {
        let id = serial_id(serial);
        Self::new(format!("quadro/{id}/"), &format!("QUADRO {}", &id[..6]))
    }

    pub fn of(product: u16, serial: &str) -> Option<Self> {
        match product {
            aquaero::USB_PRODUCT_ID => Some(Self::aquaero_usb(serial, "aquaero")),
            quadro::USB_PRODUCT_ID => Some(Self::quadro(serial)),
            _ => None,
        }
    }

    pub(crate) fn of_device(product: u16, serial: &str) -> Option<Self> {
        use coldplate_proto as proto;

        Some(match product {
            proto::aquaero4::USB_PRODUCT_ID => Self::aquaero4(serial),
            proto::d5next::USB_PRODUCT_ID => Self::d5next(serial),
            proto::aquastream::USB_PRODUCT_ID => Self::aquastream(serial),
            proto::aquastream_xt::USB_PRODUCT_ID => Self::aquastream_xt(serial),
            proto::poweradjust3::USB_PRODUCT_ID => Self::poweradjust3(serial),
            proto::highflow_usb::USB_PRODUCT_ID => Self::highflow_usb(serial),
            proto::highflow::USB_PRODUCT_ID => Self::highflow_next(serial),
            proto::leakshield::USB_PRODUCT_ID => Self::leakshield(serial),
            proto::farbwerk360::USB_PRODUCT_ID => Self::farbwerk360(serial),
            proto::farbwerk_usb::USB_PRODUCT_ID => Self::farbwerk_usb(serial),
            proto::ampinel::USB_PRODUCT_ID => Self::ampinel(serial),
            _ => return Self::of(product, serial),
        })
    }

    pub(crate) fn info(&self, slot: Slot) -> HostSensorInfo {
        HostSensorInfo {
            id: format!("{}{}", self.prefix, slot.key()),
            name: slot.name(),
            unit: slot.unit(),
            folder: vec![self.folder.clone()],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FanPart {
    Speed,
    Output,
    Voltage,
    Current,
    Power,
}

impl FanPart {
    pub(crate) const ALL: [Self; 5] = [
        Self::Speed,
        Self::Output,
        Self::Voltage,
        Self::Current,
        Self::Power,
    ];

    pub(crate) fn hundredths(
        self,
        rpm: u16,
        output: u16,
        voltage: u16,
        milliamps: u16,
        power: u16,
    ) -> i64 {
        match self {
            Self::Speed => i64::from(rpm) * 100,
            Self::Output => i64::from(output),
            Self::Voltage => i64::from(voltage),
            Self::Current => (i64::from(milliamps) + 5) / 10,
            Self::Power => i64::from(power),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Speed => "speed",
            Self::Output => "output",
            Self::Voltage => "voltage",
            Self::Current => "current",
            Self::Power => "power",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PumpPart {
    Speed,
    Voltage,
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuxOutput {
    Led(usize),
    Relay,
    Power(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Temperature(usize),
    Software(usize),
    Virtual(usize),
    Aquabus(usize),
    Amplifier(usize),
    Flow(usize),
    Fan(usize, FanPart),
    Pump(usize, PumpPart),
    Controller(usize),
    Supply,
    Firmware,
    Profile,
    Aux(AuxOutput),
}

impl Slot {
    pub(crate) fn key(self) -> String {
        match self {
            Self::Supply => "supply".into(),
            Self::Firmware => "firmware".into(),
            Self::Profile => "profile".into(),
            Self::Temperature(index) => format!("temp{}", index + 1),
            Self::Software(index) => format!("soft{}", index + 1),
            Self::Virtual(index) => format!("virtual{}", index + 1),
            Self::Aquabus(index) => format!("aquabus{}", index + 1),
            Self::Amplifier(index) => format!("amplifier{}", index + 1),
            Self::Flow(index) => format!("flow{}", index + 1),
            Self::Fan(index, part) => format!("fan{}/{}", index + 1, part.key()),
            Self::Pump(index, PumpPart::Speed) => format!("pump{}/speed", index + 1),
            Self::Pump(index, PumpPart::Voltage) => format!("pump{}/voltage", index + 1),
            Self::Pump(index, PumpPart::Current) => format!("pump{}/current", index + 1),
            Self::Controller(index) => format!("fan{}/controller", index + 1),
            Self::Aux(AuxOutput::Led(index)) => format!("aux/led{}", index + 1),
            Self::Aux(AuxOutput::Relay) => "aux/relay".into(),
            Self::Aux(AuxOutput::Power(index)) => format!("aux/power{}", index + 1),
        }
    }

    pub(crate) fn name(self) -> String {
        match self {
            Self::Supply => tr("12 V supply"),
            Self::Firmware => tr("Firmware version"),
            Self::Profile => tr("Active profile"),
            Self::Temperature(index) if index >= 8 => trf("Expansion sensor {0}", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its temperature input
            Self::Temperature(index) => trf("Temperature input {0}", &[&(index + 1)]),
            Self::Software(index) => trf("Software sensor {0}", &[&(index + 1)]),
            // i18n: a temperature the aquaero calculates from its other sensors
            Self::Virtual(index) => trf("Virtual sensor {0}", &[&(index + 1)]),
            Self::Aquabus(index) => trf("aquabus sensor {0}", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its fan amplifier
            Self::Amplifier(index) => trf("Fan amplifier temperature {0}", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its flow slot
            Self::Flow(index) => trf("Flow {0}", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Speed) => trf("Fan {0} speed", &[&(index + 1)]),
            // i18n: a value a controller measures, in percent; {0} is the number of its fan
            Self::Fan(index, FanPart::Output) => trf("Fan {0} output", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Voltage) => trf("Fan {0} voltage", &[&(index + 1)]),
            // i18n: a value a controller measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Current) => trf("Fan {0} current", &[&(index + 1)]),
            // i18n: a value a controller measures, in watts; {0} is the number of its fan
            Self::Fan(index, FanPart::Power) => trf("Fan {0} power consumption", &[&(index + 1)]),
            // i18n: {0} is the aquabus pump slot on an aquaero
            Self::Pump(index, PumpPart::Speed) => trf("aquabus pump {0} speed", &[&(index + 1)]),
            Self::Pump(index, PumpPart::Voltage) => {
                // i18n: {0} is the aquabus pump slot on an aquaero
                trf("aquabus pump {0} voltage", &[&(index + 1)])
            }
            Self::Pump(index, PumpPart::Current) => {
                // i18n: {0} is the aquabus pump slot on an aquaero
                trf("aquabus pump {0} current", &[&(index + 1)])
            }
            Self::Controller(index) => trf("Fan {0} controller output", &[&(index + 1)]),
            // i18n: {0} is the number of an LED channel on an aquaero
            Self::Aux(AuxOutput::Led(index)) => trf("LED channel {0}", &[&(index + 1)]),
            // i18n: the electrical relay on an aquaero
            Self::Aux(AuxOutput::Relay) => tr("Relay"),
            // i18n: {0} is the number of a power output on an aquaero
            Self::Aux(AuxOutput::Power(index)) => trf("Power output {0}", &[&(index + 1)]),
        }
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::Supply => Unit::Volt,
            Self::Firmware | Self::Profile | Self::Aux(_) => Unit::Number,
            Self::Temperature(_)
            | Self::Software(_)
            | Self::Virtual(_)
            | Self::Aquabus(_)
            | Self::Amplifier(_) => Unit::Celsius,
            Self::Flow(_) => Unit::LitrePerHour,
            Self::Fan(_, FanPart::Speed) | Self::Pump(_, PumpPart::Speed) => Unit::Rpm,
            Self::Fan(_, FanPart::Output) | Self::Controller(_) => Unit::Percent,
            Self::Fan(_, FanPart::Voltage) | Self::Pump(_, PumpPart::Voltage) => Unit::Volt,
            Self::Pump(_, PumpPart::Current) => Unit::Milliampere,
            Self::Fan(_, FanPart::Current) => Unit::Ampere,
            Self::Fan(_, FanPart::Power) => Unit::Watt,
        }
    }
}
