use std::time::Instant;

use coldplate_device::hidraw::Found;
use coldplate_ipc::HostSensorInfo;

use crate::readings::SpeedInput;

pub(crate) trait Board {
    fn product(&self) -> u16;
    fn look(&mut self, nodes: &[Found], devices: &[Found], on: bool) -> bool;
    fn poll(&mut self, now: Instant) -> bool;
    fn invalidate(&mut self);
    fn sensors(&self) -> Vec<HostSensorInfo>;
    fn sample(&mut self, values: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>);
    fn problem(&self, serial: &str) -> String;
}

macro_rules! boards {
    ($($name:ident: $module:ident),+ $(,)?) => {
        #[derive(Default)]
        pub(crate) struct Boards {
            $(pub $name: crate::$module::Watch,)+
        }

        impl Boards {
            fn all(&self) -> Vec<&dyn Board> {
                vec![$(&self.$name),+]
            }

            fn all_mut(&mut self) -> Vec<&mut dyn Board> {
                vec![$(&mut self.$name),+]
            }
        }
    };
}

boards! {
    shields: leakshield,
    pumps: d5next,
    aquastreams: aquastream,
    xt_pumps: aquastream_xt,
    poweradjusts: poweradjust3,
    flow_meters: highflow_usb,
    ampinel: ampinel,
    farbwerk_usb: farbwerk_usb,
    highflow_next: highflow_next,
    farbwerk360: farbwerk360,
    aquaero4s: aquaero4,
}

impl Board for crate::aquaero4::Watch {
    fn product(&self) -> u16 {
        coldplate_proto::aquaero4::USB_PRODUCT_ID
    }

    fn look(&mut self, nodes: &[Found], _: &[Found], on: bool) -> bool {
        Self::look(self, nodes, on)
    }

    fn poll(&mut self, now: Instant) -> bool {
        Self::poll(self, now)
    }

    fn invalidate(&mut self) {
        Self::invalidate(self);
    }

    fn sensors(&self) -> Vec<HostSensorInfo> {
        Self::sensors(self).collect()
    }

    fn sample(&mut self, values: &mut Vec<Option<i64>>, _: &mut Vec<SpeedInput>) {
        Self::sample(self, values);
    }

    fn problem(&self, _: &str) -> String {
        String::new()
    }
}

impl Boards {
    pub fn look(&mut self, nodes: &[Found], devices: &[Found], on: bool) -> bool {
        let mut changed = false;
        for board in self.all_mut() {
            changed |= board.look(nodes, devices, on);
        }
        changed
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for board in self.all_mut() {
            changed |= board.poll(now);
        }
        changed | self.shields.check_feeds()
    }

    pub fn invalidate(&mut self) {
        for board in self.all_mut() {
            board.invalidate();
        }
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.all().into_iter().flat_map(|board| board.sensors())
    }

    pub fn sample(&mut self, values: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for board in self.all_mut() {
            board.sample(values, speeds);
        }
    }

    pub fn problem(&self, product: u16, serial: &str) -> String {
        let board = self.all().into_iter().find(|b| b.product() == product);
        board.map(|b| b.problem(serial)).unwrap_or_default()
    }
}
