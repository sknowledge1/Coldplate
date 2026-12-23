use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_proto::devices;
use slint::{ComponentHandle, Model};

use super::super::{Controller, RestartNote};
use super::APP_ID;
use super::login::packaging;

pub const OWN_DEVICE: &str = "device";

const ALARMS: &str = tr_later("Alarms");
// i18n: a page of the Windows software that Coldplate does not have yet
const ALARM_ACTIONS: &str = tr_later("Alarm Actions");
// i18n: a page of the Windows software that Coldplate does not have yet
const ALARM_CONFIGURATION: &str = tr_later("Alarm Configuration");
const AQUABUS: &str = tr_later("Aquabus");
// i18n: a page of the Windows software that Coldplate does not have yet
const CONFIGURATION: &str = tr_later("Configuration");
const DATA_LOG: &str = tr_later("Data Log");
const DISPLAY: &str = tr_later("Display");
const FAN: &str = tr_later("Fan");
const PROFILES: &str = tr_later("Profiles");
const PUMP: &str = tr_later("Pump");
// i18n: a page of the Windows software that Coldplate does not have yet
const PUMPS: &str = tr_later("Pumps");
const SENSORS: &str = tr_later("Sensors");
const STATUS: &str = tr_later("Status");
// i18n: a page of the Windows software that Coldplate does not have yet
const TIMER: &str = tr_later("Timer");
// i18n: a page of the Windows software that Coldplate does not have yet
const TIME_SETTINGS: &str = tr_later("Time Settings");

fn missing_pages(product: u16, usb_name: &str) -> &'static [&'static str] {
    match product {
        coldplate_proto::leakshield::USB_PRODUCT_ID => {
            &["LEAKSHIELD", DISPLAY, "RGBpx", ALARMS, STATUS, PROFILES]
        }
        coldplate_proto::d5next::USB_PRODUCT_ID => &[DISPLAY, PROFILES],
        coldplate_proto::aquastream::USB_PRODUCT_ID => &[PUMP, FAN, ALARMS, DISPLAY, PROFILES],
        coldplate_proto::aquaero::USB_PRODUCT_ID => &[
            PUMPS,
            ALARM_ACTIONS,
            ALARM_CONFIGURATION,
            TIMER,
            DATA_LOG,
            AQUABUS,
        ],
        coldplate_proto::quadro::USB_PRODUCT_ID
        | coldplate_proto::highflow::USB_PRODUCT_ID
        | coldplate_proto::farbwerk360::USB_PRODUCT_ID
        | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID => &[PROFILES],
        coldplate_proto::poweradjust3::USB_PRODUCT_ID => &[FAN, ALARMS],
        coldplate_proto::ampinel::USB_PRODUCT_ID => {
            &["AMPINEL", DISPLAY, "RGBpx", ALARMS, PROFILES]
        }
        coldplate_proto::highflow_usb::USB_PRODUCT_ID
            if usb_name.to_ascii_lowercase().contains("mps flow") =>
        {
            &[CONFIGURATION, ALARMS]
        }
        coldplate_proto::highflow_usb::USB_PRODUCT_ID => &[ALARMS],
        devices::VISION => &[SENSORS, DISPLAY, TIME_SETTINGS, ALARMS, PROFILES],
        _ => &[],
    }
}

fn other_note(device: &coldplate_ipc::SeenDevice, seen: &[coldplate_ipc::SeenDevice]) -> String {
    let beside = |products: &[u16]| seen.iter().any(|other| products.contains(&other.product));
    match device.product {
        coldplate_proto::farbwerk_usb::USB_PRODUCT_ID => {
            // i18n: coldplatectl farbwerk --serial NUMBER status is a command.
            tr(
                "Use coldplatectl farbwerk --serial NUMBER status to read the inputs and RGB levels.",
            )
        }
        coldplate_proto::highflow_usb::USB_PRODUCT_ID => {
            if !coldplate_proto::highflow_usb::is_flow_meter(&device.name) {
                return tr(
                    "The USB name does not identify a flow meter. Check the readings from Linux against your device.",
                );
            }
            if device.serial.is_empty() {
                return tr(
                    "Without a USB serial number, Coldplate can only show readings from Linux.",
                );
            }
            // i18n: coldplatectl highflow-usb --serial NUMBER status is a command.
            tr("Use coldplatectl highflow-usb --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::ampinel::USB_PRODUCT_ID => {
            // i18n: coldplatectl ampinel --serial NUMBER status is a command.
            tr(
                "Use coldplatectl ampinel --serial NUMBER status for a USB reading. Coldplate cannot read alarms or change protection settings.",
            )
        }
        coldplate_proto::poweradjust3::USB_PRODUCT_ID => {
            // i18n: coldplatectl poweradjust3 --serial NUMBER status is a command.
            tr("Use coldplatectl poweradjust3 --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::aquastream_xt::USB_PRODUCT_ID => {
            // i18n: coldplatectl aquastream-xt --serial NUMBER status is a command.
            tr("Use coldplatectl aquastream-xt --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::aquastream::USB_PRODUCT_ID => {
            // i18n: coldplatectl aquastream-ultimate --serial NUMBER status is a command.
            tr("Use coldplatectl aquastream-ultimate --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::d5next::USB_PRODUCT_ID => {
            // i18n: coldplatectl d5next --serial NUMBER is a command.
            tr(
                "Use coldplatectl d5next --serial NUMBER with status for readings, get for settings or dump to save the reports and a backup.",
            )
        }
        coldplate_proto::leakshield::USB_PRODUCT_ID => {
            // i18n: coldplatectl leakshield --serial NUMBER status is a command.
            tr(
                "The two temperatures are measured on the electronics. Open Sensors to send live pump speed and flow. Use coldplatectl leakshield --serial NUMBER status for a reading.",
            )
        }
        coldplate_proto::aquaero::USB_PRODUCT_ID
            if beside(&[
                coldplate_proto::octo::USB_PRODUCT_ID,
                coldplate_proto::quadro::USB_PRODUCT_ID,
                coldplate_proto::d5next::USB_PRODUCT_ID,
            ]) =>
        {
            // i18n: on an aquaero's page; aquabus is the name of a connection between devices
            tr(
                "If aquabus connects your OCTO, QUADRO or D5 NEXT to this aquaero, the aquaero controls its outputs. Changes made over USB have no effect on them.",
            )
        }
        coldplate_proto::quadro::USB_PRODUCT_ID => {
            // i18n: aquabus is the name of a connection between devices
            tr(
                "Use this serial number with coldplatectl quadro --serial NUMBER. If aquabus connects this QUADRO to an aquaero, the aquaero controls the outputs.",
            )
        }
        devices::AQUADUCT_II_III | devices::AQUADUCT_IV_V => tr(
            "These two generations share a USB ID. Check the label on the unit for the exact model.",
        ),
        devices::AQUAERO_4 if beside(&[coldplate_proto::quadro::USB_PRODUCT_ID]) => {
            // i18n: on an aquaero's page; aquabus is the name of a connection between devices
            tr(
                "If aquabus connects your QUADRO to this aquaero, the aquaero controls its outputs. Changes made over USB have no effect on them.",
            )
        }
        devices::TUBEMETER => tr("Coldplate cannot yet read the coolant level."),
        _ if !device.kind.is_empty() && devices::legacy(device.product, &device.name).is_some() => {
            tr(
                "Coldplate identifies this multiswitch by its USB name. It cannot yet control the outputs.",
            )
        }
        _ => String::new(),
    }
}

pub fn device_key(device: &coldplate_ipc::SeenDevice) -> String {
    if !device.usb_port.is_empty() {
        format!("{:04x}:port-{}", device.product, device.usb_port)
    } else if let Some(sensors) = &device.hwmon
        && !sensors.port.is_empty()
    {
        format!("{:04x}:port-{}", device.product, sensors.port)
    } else if device.serial.is_empty() {
        format!("{:04x}:{}", device.product, device.name)
    } else if matches!(
        device.product,
        coldplate_proto::highflow_usb::USB_PRODUCT_ID
            | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID
            | coldplate_proto::ampinel::USB_PRODUCT_ID
    ) {
        format!("{:04x}:sn-{}", device.product, device.serial)
    } else {
        device.serial.clone()
    }
}

pub fn device_places(order: &[String], others: &[String]) -> Vec<i32> {
    let keys: Vec<&str> = std::iter::once(OWN_DEVICE)
        .chain(others.iter().map(String::as_str))
        .collect();
    let mut places: Vec<i32> = Vec::new();
    for key in order {
        let found = keys.iter().position(|known| known == key).or_else(|| {
            ["f003", "f00a", "f015"].iter().find_map(|model| {
                let current = format!("{model}:sn-{key}");
                if order.contains(&current) {
                    return None;
                }
                keys.iter().position(|known| known == &current)
            })
        });
        if let Some(found) = found {
            let place = found as i32 - 1;
            if !places.contains(&place) {
                places.push(place);
            }
        }
    }
    for place in -1..others.len() as i32 {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

impl Controller {
    pub(in crate::controller) fn device_name(&self) -> String {
        self.device
            .as_ref()
            .map(|device| device.name.clone())
            .or_else(|| {
                self.seen
                    .iter()
                    .find(|seen| seen.supported)
                    .map(|seen| seen.name.clone())
            })
            .filter(|name| !name.is_empty())
            .or_else(|| Some(self.play.ui.known_device.clone()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "OCTO".to_string())
    }

    pub fn open_other_device_when_seen(&mut self, place: usize, view: crate::DeviceView) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.other_page_waits = Some((window.get_page(), place, view));
        self.refresh_device_names();
    }

    pub(in crate::controller) fn note_open_device(&mut self) {
        if self
            .restart_note
            .as_ref()
            .is_some_and(|note| note.page.is_some() || !note.groups.is_empty())
        {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        let devices = app.get_other_devices();
        let groups = devices
            .iter()
            .filter(|device| device.expanded)
            .map(|device| (device.usb_id, device.identity))
            .collect();
        let page = (window.get_page() == crate::Page::OtherDevice)
            .then(|| devices.row_data(app.get_other_selected() as usize))
            .flatten()
            .map(|device| (device.usb_id, device.identity, app.get_other_view()));
        self.restart_note = Some(RestartNote {
            groups,
            page,
            overview: None,
        });
    }

    pub(in crate::controller) fn leave_restart_page(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let Some(note) = self.restart_note.as_mut() else {
            return;
        };
        let Some((usb_id, identity, view)) = &note.page else {
            return;
        };
        let app = window.global::<crate::App>();
        let stays = match window.get_page() {
            crate::Page::OtherDevice => {
                note.overview.is_none()
                    && app.get_other_view() == *view
                    && app
                        .get_other_devices()
                        .row_data(app.get_other_selected() as usize)
                        .is_some_and(|device| {
                            device.usb_id == *usb_id && device.identity == *identity
                        })
            }
            crate::Page::Overview => note
                .overview
                .is_none_or(|shown| shown == window.global::<crate::Pages>().get_current()),
            _ => false,
        };
        if !stays {
            note.page = None;
        }
    }

    pub(in crate::controller) fn refresh_device_names(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        app.set_device_name(self.device_name().into());
        app.set_several_aquaeros(
            self.seen
                .iter()
                .filter(|seen| seen.product == coldplate_proto::aquaero::USB_PRODUCT_ID)
                .count()
                > 1,
        );
        let previous = app.get_other_devices();
        let selected = previous.row_data(app.get_other_selected() as usize);
        let mut others: Vec<crate::OtherDevice> = self
            .seen
            .iter()
            .filter(|seen| !seen.supported)
            .map(|seen| {
                let source = coldplate_engine::readings::Source::of(seen.product, &seen.serial);
                let copies = self.seen.iter().filter(|device| device.product == seen.product).count();
                let identity = device_key(seen);
                let aquaero = seen.product == coldplate_proto::aquaero::USB_PRODUCT_ID;
                let status = seen.aquaero.or(seen.aquaero_monitor).filter(|_| aquaero);
                let family = devices::legacy(seen.product, &seen.name)
                    .filter(|_| !seen.kind.is_empty() || devices::lookup(seen.product).is_some());
                let mut name = if aquaero {
                    status.and_then(|s| coldplate_proto::aquaero::Model::from_hardware(s.hardware))
                        .map_or("aquaero", |model| model.name()).to_owned()
                } else if let Some(model) = family && seen.usb_port.is_empty() {
                    if seen.name == trf("Device {0}", &[&format!("{:04x}", seen.product)]) {
                        model.name.to_owned()
                    } else {
                        devices::shown_name(seen.product, &seen.name)
                    }
                } else {
                    seen.name.clone()
                };
                if aquaero && copies > 1 && !seen.serial.is_empty() {
                    name = coldplate_engine::readings::Source::aquaero_usb(&seen.serial, &name).name;
                }
                let mut prefix = String::new();
                let mut location = String::new();
                if let Some(mut source) = source {
                    if seen.product == coldplate_proto::quadro::USB_PRODUCT_ID && copies > 1 {
                        name.clone_from(&source.name);
                    }
                    prefix = format!("host/{}", source.prefix);
                    if aquaero && self.aquaero_readings(&seen.serial, &prefix).iter()
                        .any(|(_, info)| info.id.starts_with("host/aquaero/")) {
                        source.folder = coldplate_engine::aquaero::folder_name();
                    }
                    let place = |folder: &str| format!("{} › {folder}", tr("This computer"));
                    // i18n: below a device's readings; {0} and {1} are places in the list of values
                    location = trf(
                        "These values are listed under \"{0}\". The kernel driver's values of this device, if it gives any, are listed under \"{1}\".",
                        &[&place(&source.folder), &place(&tr("Mainboard"))],
                    );
                } else if let Some(sensors) = &seen.hwmon {
                    if !sensors.chip.is_empty() {
                        prefix = format!("host/{}/", sensors.chip);
                    }
                    if copies > 1 && seen.usb_port.is_empty() {
                        let code = match coldplate_engine::host::chip_code(&sensors.chip) {
                            Some((_, code)) => code.to_owned(),
                            None if !sensors.port.is_empty() => sensors.port.clone(),
                            None => format!("{:08x}", coldplate_ipc::short_hash(if seen.serial.is_empty() { &identity } else { &seen.serial })),
                        };
                        name = match seen.product {
                            coldplate_proto::aquastream::USB_PRODUCT_ID => format!("ULTIMATE {code}"),
                            coldplate_proto::aquastream_xt::USB_PRODUCT_ID => format!("XT {code}"),
                            _ => format!("{name} {code}"),
                        };
                    }
                    // i18n: {0} is the path to a folder of sensor readings
                    location = trf(
                        "Linux supplies these readings. Find them under “{0}” to add them to a page, a log or an automation.",
                        &[&format!("{} › {}", tr("This computer"), tr("Mainboard"))],
                    );
                }
                let usb_id = format!("0c70:{:04x}", seen.product);
                let missing: Vec<crate::WantedPage> = missing_pages(seen.product, &seen.name)
                    .iter()
                    .map(|page| crate::WantedPage {
                        name: tr(page).into(),
                        request: devices::lookup(seen.product)
                            .map(|known| format!("{} · {page}", known.name))
                            .unwrap_or_default()
                            .into(),
                    })
                    .collect();
                crate::OtherDevice {
                    readable: seen.hwmon.is_some()
                        || !prefix.is_empty()
                        || matches!(
                            seen.product,
                            coldplate_proto::farbwerk360::USB_PRODUCT_ID
                                | coldplate_proto::aquastream_xt::USB_PRODUCT_ID
                        ),
                    missing: missing.as_slice().into(),
                    aquaero,
                    aquaero_monitor: seen.aquaero_monitor.is_some(),
                    aquaero_read_only: seen.aquaero_monitor.is_some() && seen.aquaero_read_only,
                    firmware: status.map(|s| s.firmware.to_string()).unwrap_or_default().into(),
                    hardware: status.map(|s| s.hardware.to_string()).unwrap_or_default().into(),
                    structure: status.map(|s| s.structure.to_string()).unwrap_or_default().into(),
                    expanded: previous.iter().any(|d| d.expanded && d.usb_id == usb_id && d.identity == identity)
                        || (!previous.iter().any(|d| d.usb_id == usb_id && d.identity == identity)
                            && self.restart_note.as_ref().is_some_and(|note| {
                                note.groups.iter().any(|(u, i)| *u == usb_id && *i == identity)
                            })),
                    d5next: seen.product == coldplate_proto::d5next::USB_PRODUCT_ID,
                    aquastream: matches!(seen.product, coldplate_proto::aquastream::USB_PRODUCT_ID | coldplate_proto::aquastream_xt::USB_PRODUCT_ID),
                    xt: seen.product == coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
                    flow_meter: seen.product == coldplate_proto::highflow_usb::USB_PRODUCT_ID
                        && coldplate_proto::highflow_usb::is_flow_meter(&seen.name),
                    ampinel: seen.product == coldplate_proto::ampinel::USB_PRODUCT_ID,
                    poweradjust: seen.product == coldplate_proto::poweradjust3::USB_PRODUCT_ID,
                    leakshield: seen.product == coldplate_proto::leakshield::USB_PRODUCT_ID,
                    usb_problem: seen.hwmon.as_ref().map(|linux| linux.usb_problem.as_str()).unwrap_or_default().into(),
                    quadro: seen.product == coldplate_proto::quadro::USB_PRODUCT_ID,
                    farbwerk_usb: seen.product == coldplate_proto::farbwerk_usb::USB_PRODUCT_ID,
                    farbwerk: seen.product == coldplate_proto::farbwerk360::USB_PRODUCT_ID,
                    highflow: seen.product == coldplate_proto::highflow::USB_PRODUCT_ID,
                    hwmon: seen.hwmon.is_some(),
                    identity: identity.into(),
                    name: name.into(),
                    kind: family.map_or_else(|| seen.kind.clone(), |model| tr(model.kind)).into(),
                    usb_family: family.map_or("", |model| model.name).into(),
                    usb_port: seen.usb_port.as_str().into(),
                    usb_id: usb_id.into(),
                    serial: seen.serial.as_str().into(),
                    kernel_driver: seen.kernel_driver,
                    unreachable: seen.unreachable,
                    note: other_note(seen, &self.seen).into(),
                    prefix: prefix.into(),
                    location: location.into(),
                    reading: seen.reading_problem().into(),
                }
            })
            .collect();
        if window.get_page() == crate::Page::OtherDevice
            && let Some(selected) = selected
        {
            if let Some(place) = others.iter().position(|device| {
                device.usb_id == selected.usb_id && device.identity == selected.identity
            }) {
                app.set_other_selected(place as i32);
            } else {
                if let Some(note) = self.restart_note.as_mut()
                    && let Some((usb_id, identity, view)) = &note.page
                    && *usb_id == selected.usb_id
                    && *identity == selected.identity
                    && *view == app.get_other_view()
                {
                    note.overview = Some(window.global::<crate::Pages>().get_current());
                }
                app.set_other_selected(0);
                window.set_page(crate::Page::Overview);
            }
        }
        if let Some(note) = &self.restart_note
            && let (Some((usb_id, identity, view)), Some(shown)) = (&note.page, note.overview)
            && window.get_page() == crate::Page::Overview
            && window.global::<crate::Pages>().get_current() == shown
            && let Some(place) = others
                .iter()
                .position(|device| device.usb_id == *usb_id && device.identity == *identity)
        {
            let device = &mut others[place];
            device.expanded |= device.readable;
            app.set_other_selected(place as i32);
            app.set_other_view(*view);
            window.set_page(crate::Page::OtherDevice);
        }
        if let Some((page, place, view)) = self.other_page_waits
            && let Some(device) = others.get_mut(place)
        {
            self.other_page_waits = None;
            if page == window.get_page() {
                app.set_other_selected(place as i32);
                device.expanded = device.readable;
                app.set_other_view(if view == crate::DeviceView::Rgb {
                    if device.farbwerk_usb && device.expanded {
                        view
                    } else {
                        crate::DeviceView::Details
                    }
                } else if (device.d5next
                    && device.expanded
                    && matches!(
                        view,
                        crate::DeviceView::Pump
                            | crate::DeviceView::Rgbpx
                            | crate::DeviceView::Fans
                            | crate::DeviceView::Alarms
                    ))
                    || (device.xt
                        && matches!(
                            view,
                            crate::DeviceView::Pump
                                | crate::DeviceView::Fans
                                | crate::DeviceView::Alarms
                        ))
                {
                    view
                } else if view == crate::DeviceView::Pump
                    || (view == crate::DeviceView::Controllers && !device.aquaero)
                {
                    crate::DeviceView::Details
                } else if device.farbwerk {
                    match view {
                        crate::DeviceView::Rgbpx => view,
                        crate::DeviceView::Fans | crate::DeviceView::Sensors => {
                            crate::DeviceView::Sensors
                        }
                        _ => crate::DeviceView::Details,
                    }
                } else if matches!(
                    view,
                    crate::DeviceView::Display
                        | crate::DeviceView::Alarms
                        | crate::DeviceView::Standby
                        | crate::DeviceView::Aquabus
                        | crate::DeviceView::UsbCurrent
                ) || (matches!(view, crate::DeviceView::Rgbpx | crate::DeviceView::Names)
                    && device.highflow)
                {
                    if device.expanded
                        && (device.highflow
                            || (device.quadro && view == crate::DeviceView::Aquabus))
                    {
                        view
                    } else {
                        crate::DeviceView::Details
                    }
                } else if device.hwmon
                    && matches!(view, crate::DeviceView::Fans | crate::DeviceView::Sensors)
                {
                    crate::DeviceView::Sensors
                } else if device.expanded
                    && !device.hwmon
                    && (!matches!(view, crate::DeviceView::Names | crate::DeviceView::Rgbpx)
                        || device.quadro)
                {
                    view
                } else {
                    crate::DeviceView::Details
                });
                window.set_page(crate::Page::OtherDevice);
            }
        }
        if app.get_other_selected() >= others.len() as i32 {
            app.set_other_selected(0);
            if window.get_page() == crate::Page::OtherDevice {
                window.set_page(crate::Page::Overview);
            }
        }
        app.set_other_devices(slint::ModelRc::from(std::rc::Rc::new(
            slint::VecModel::from(others),
        )));
        self.refresh_other_readings();
        app.set_probe_command(
            match packaging() {
                (true, _) => format!("flatpak run --command=coldplatectl {APP_ID} probe"),
                _ => "coldplatectl probe".to_string(),
            }
            .into(),
        );
        self.refresh_device_order();
    }

    fn other_keys(&self) -> Vec<String> {
        self.seen
            .iter()
            .filter(|seen| !seen.supported)
            .map(device_key)
            .collect()
    }

    pub(in crate::controller) fn refresh_device_order(&mut self) {
        let places = device_places(&self.play.ui.device_order, &self.other_keys());
        if let Some(window) = self.window.upgrade() {
            window
                .global::<crate::App>()
                .set_device_places(slint::ModelRc::from(std::rc::Rc::new(
                    slint::VecModel::from(places),
                )));
        }
    }

    pub(in crate::controller) fn move_device(&mut self, place: i32, by: i32) {
        let others = self.other_keys();
        let mut places = device_places(&self.play.ui.device_order, &others);
        let Some(from) = usize::try_from(place)
            .ok()
            .filter(|from| *from < places.len())
        else {
            return;
        };
        let Some(to) = from
            .checked_add_signed(by as isize)
            .filter(|to| *to < places.len())
        else {
            return;
        };
        places.swap(from, to);
        let shown: Vec<String> = places
            .iter()
            .map(|&place| match usize::try_from(place) {
                Ok(other) => others[other].clone(),
                Err(_) => OWN_DEVICE.to_string(),
            })
            .collect();
        let absent: Vec<String> = self
            .play
            .ui
            .device_order
            .iter()
            .filter(|key| !shown.contains(key))
            .cloned()
            .collect();
        self.play.ui.device_order = shown.into_iter().chain(absent).collect();
        self.save_ui();
        self.refresh_device_order();
    }
}
