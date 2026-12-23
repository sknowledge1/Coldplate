use std::collections::BTreeMap;

use coldplate_proto::{aquaero, devices::USB_VENDOR_ID};
use hidapi::{HidApi, HidDevice};

use crate::{
    Device, Interface,
    collect::{Reader, Target},
    record::Fault,
};

pub(super) const COPIES: bool = false;

pub(super) fn discover() -> Vec<Target> {
    let Ok(api) = HidApi::new() else {
        return vec![];
    };
    let mut groups = BTreeMap::new();
    for info in api
        .device_list()
        .filter(|d| d.vendor_id() == USB_VENDOR_ID && d.usage_page() >= 0xff00)
    {
        let pid = info.product_id();
        let number = u8::try_from(info.interface_number()).ok();
        let handle = info.open_device(&api).ok();
        let key = handle
            .as_ref()
            .and_then(|h| h.get_container_id().ok())
            .map_or_else(
                || info.path().to_string_lossy().into_owned(),
                |g| format!("{pid}-{}-{}-{}-{:?}", g.data1, g.data2, g.data3, g.data4),
            );
        let (device, reader) = groups.entry(key.clone()).or_insert_with(|| {
            let mut d = Device::new(pid);
            d.key = key;
            (d, None)
        });
        let mut data = [0u8; 8192];
        let mut interface = Interface {
            number,
            kind: "denied",
            ..Default::default()
        };
        if let Some(h) = handle
            && let Ok(len) = h.get_report_descriptor(&mut data)
            && len < data.len()
        {
            interface = Interface::describe(number, &data[..len]);
            if let Some(status) = interface.status_size(pid) {
                let padded_status = (pid == aquaero::USB_PRODUCT_ID
                    && interface.descriptor.get("input_0c") == Some(&1038))
                .then_some(status);
                *reader = Some(Windows {
                    hid: h,
                    padded_status,
                });
            }
        }
        device.interfaces.push(interface);
    }
    groups
        .into_values()
        .map(|(device, reader)| Target {
            device,
            copy: None,
            open: Box::new(move || {
                reader
                    .map(|r| Box::new(r) as Box<dyn Reader>)
                    .ok_or("access_denied")
            }),
        })
        .collect()
}

struct Windows {
    hid: HidDevice,
    padded_status: Option<usize>,
}

impl Reader for Windows {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let mut data = vec![0u8; 4096];
        let size = self.hid.read_timeout(&mut data, 150).map_err(|_| ())?;
        data.truncate(size);
        if let Some(status) = self.padded_status
            && size == 1038
            && data[0] == 1
            && data[status..].iter().all(|&byte| byte == 0)
        {
            data.truncate(status);
        }
        Ok((size > 0).then_some(data))
    }
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        let mut data = vec![0u8; len];
        data[0] = id;
        let size = self
            .hid
            .get_feature_report(&mut data)
            .map_err(|error| Fault::Other(error.to_string()))?;
        if size > len {
            return Err(Fault::Other("the answer is too long".into()));
        }
        data.truncate(size);
        Ok(data)
    }
}
