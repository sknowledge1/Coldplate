use std::collections::BTreeMap;

use coldplate_proto::devices::USB_VENDOR_ID;
use hidapi::{HidApi, HidDevice};

use crate::{
    Device, Interface,
    collect::{Reader, Target},
};

pub(super) fn discover() -> Vec<Target> {
    HidApi::disable_device_discovery();
    let Ok(mut api) = HidApi::new() else {
        return vec![];
    };
    if api.add_devices(USB_VENDOR_ID, 0).is_err() {
        return vec![];
    }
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
            if interface.status_size(pid).is_some() {
                *reader = Some(Windows(h));
            }
        }
        device.interfaces.push(interface);
    }
    groups
        .into_values()
        .map(|(device, reader)| Target {
            device,
            open: Box::new(move || {
                reader
                    .map(|r| Box::new(r) as Box<dyn Reader>)
                    .ok_or("access_denied")
            }),
        })
        .collect()
}

struct Windows(HidDevice);

impl Reader for Windows {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let mut data = vec![0u8; 4096];
        let size = self.0.read_timeout(&mut data, 150).map_err(|_| ())?;
        data.truncate(size);
        Ok((size > 0).then_some(data))
    }
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, ()> {
        let mut data = vec![0u8; len];
        data[0] = id;
        let size = self.0.get_feature_report(&mut data).map_err(|_| ())?;
        if size > len {
            return Err(());
        }
        data.truncate(size);
        Ok(data)
    }
}
