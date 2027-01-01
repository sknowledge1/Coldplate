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
const CONTROLLERS: &str = tr_later("Controllers");
const DATA_LOG: &str = tr_later("Data Log");
const DISPLAY: &str = tr_later("Display");
const FAN: &str = tr_later("Fan");
const FANS: &str = tr_later("Fans");
// i18n: a page of the Windows software that Coldplate does not have yet
const INFORMATION_PAGES: &str = tr_later("Information Pages");
// i18n: a page of the Windows software that Coldplate does not have yet; the VISION's infrared receiver
const INFRARED: &str = tr_later("Infrared");
const NAMES: &str = tr_later("Names");
const OUTPUTS: &str = tr_later("Outputs");
const PROFILES: &str = tr_later("Profiles");
const PUMP: &str = tr_later("Pump");
// i18n: a page of the Windows software that Coldplate does not have yet
const PUMPS: &str = tr_later("Pumps");
const RGB_OUTPUTS: &str = tr_later("RGB Outputs");
const SENSORS: &str = tr_later("Sensors");
const STANDBY: &str = tr_later("Standby");
const STATUS: &str = tr_later("Status");
// i18n: the device's own settings, in the navigation
const SYSTEM: &str = tr_later("System");
// i18n: a page for the clock and relay switching times
const TIMER: &str = tr_later("Timer");
// i18n: a page of the Windows software that Coldplate does not have yet
const TIME_SETTINGS: &str = tr_later("Time Settings");
// i18n: a page of the Windows software that Coldplate does not have yet
const USER_INTERFACE: &str = tr_later("User Interface");
const USB_CURRENT: &str = tr_later("USB Current");

fn device_pages(product: u16) -> &'static [(crate::DeviceView, &'static str)] {
    use crate::DeviceView;
    match product {
        coldplate_proto::leakshield::USB_PRODUCT_ID => &[
            (DeviceView::Missing, "LEAKSHIELD"),
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Missing, DISPLAY),
            (DeviceView::Missing, "RGBpx"),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Missing, STATUS),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::d5next::USB_PRODUCT_ID => &[
            (DeviceView::Pump, PUMP),
            (DeviceView::Fans, FAN),
            (DeviceView::Rgbpx, "RGBpx"),
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Alarms, ALARMS),
            (DeviceView::Display, DISPLAY),
            (DeviceView::Profiles, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::highflow::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Rgbpx, "RGBpx"),
            (DeviceView::Alarms, ALARMS),
            (DeviceView::Display, DISPLAY),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Standby, STANDBY),
            (DeviceView::Aquabus, AQUABUS),
            (DeviceView::UsbCurrent, USB_CURRENT),
            (DeviceView::Names, NAMES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::quadro::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Fans, FANS),
            (DeviceView::Rgbpx, "RGBpx"),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Names, NAMES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::ampinel::USB_PRODUCT_ID => &[
            (DeviceView::Missing, "AMPINEL"),
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Missing, DISPLAY),
            (DeviceView::Missing, "RGBpx"),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::aquaero::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Controllers, CONTROLLERS),
            (DeviceView::Fans, FANS),
            (DeviceView::Outputs, OUTPUTS),
            (DeviceView::Missing, PUMPS),
            (DeviceView::Missing, USER_INTERFACE),
            (DeviceView::Missing, INFORMATION_PAGES),
            (DeviceView::AlarmActions, ALARM_ACTIONS),
            (DeviceView::Alarms, ALARM_CONFIGURATION),
            (DeviceView::Missing, TIMER),
            (DeviceView::Missing, DATA_LOG),
            (DeviceView::Missing, AQUABUS),
            (DeviceView::Names, NAMES),
            (DeviceView::Details, SYSTEM),
        ],
        devices::AQUAERO_4 => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Controllers, CONTROLLERS),
            (DeviceView::Alarms, ALARMS),
            (DeviceView::Timer, TIMER),
            (DeviceView::Aquabus, AQUABUS),
            (DeviceView::Profiles, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::farbwerk360::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Rgbpx, "RGBpx"),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::farbwerk_usb::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Rgb, RGB_OUTPUTS),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::aquastream::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Missing, PUMP),
            (DeviceView::Missing, FAN),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Missing, DISPLAY),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::aquastream_xt::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Pump, PUMP),
            (DeviceView::Fans, FAN),
            (DeviceView::Alarms, ALARMS),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::poweradjust3::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Missing, FAN),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Details, SYSTEM),
        ],
        coldplate_proto::highflow_usb::USB_PRODUCT_ID => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Missing, CONFIGURATION),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Details, SYSTEM),
        ],
        devices::VISION => &[
            (DeviceView::Missing, SENSORS),
            (DeviceView::Missing, DISPLAY),
            (DeviceView::Missing, INFRARED),
            (DeviceView::Missing, "RGB"),
            (DeviceView::Missing, TIME_SETTINGS),
            (DeviceView::Missing, ALARMS),
            (DeviceView::Missing, PROFILES),
            (DeviceView::Details, SYSTEM),
        ],
        _ => &[
            (DeviceView::Sensors, SENSORS),
            (DeviceView::Details, SYSTEM),
        ],
    }
}

fn page_kind(page: &str) -> crate::PageKind {
    use crate::PageKind;
    match page {
        SENSORS | USB_CURRENT => PageKind::Sensors,
        PUMP | PUMPS | CONTROLLERS => PageKind::Pump,
        FAN | FANS | OUTPUTS => PageKind::Fan,
        ALARMS | ALARM_ACTIONS | ALARM_CONFIGURATION => PageKind::Alarms,
        "RGBpx" | RGB_OUTPUTS => PageKind::Rgbpx,
        DISPLAY => PageKind::Display,
        AQUABUS => PageKind::Aquabus,
        PROFILES => PageKind::Profiles,
        STANDBY => PageKind::Standby,
        NAMES => PageKind::Names,
        SYSTEM => PageKind::System,
        _ => PageKind::Other,
    }
}

fn other_note(device: &coldplate_ipc::SeenDevice, seen: &[coldplate_ipc::SeenDevice]) -> String {
    let beside = |products: &[u16]| seen.iter().any(|other| products.contains(&other.product));
    match device.product {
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
            String::new()
        }
        coldplate_proto::leakshield::USB_PRODUCT_ID => {
            tr("The two temperatures are measured on the electronics.")
        }
        coldplate_proto::ampinel::USB_PRODUCT_ID => {
            tr("Coldplate cannot read alarms or change protection settings.")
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
        devices::AQUADUCT_II_III | devices::AQUADUCT_IV_V => tr(
            "These two generations share a USB ID. Check the label on the unit for the exact model.",
        ),
        devices::AQUAERO_4 if beside(&[coldplate_proto::quadro::USB_PRODUCT_ID]) => {
            // i18n: on an aquaero's page; aquabus is the name of a connection between devices
            tr(
                "If aquabus connects your QUADRO to this aquaero, the aquaero controls its outputs. Changes made over USB have no effect on them.",
            )
        }
        devices::AQUAERO_4 => String::new(),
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
        let previous = app.get_other_devices();
        let selected = previous.row_data(app.get_other_selected() as usize);
        let mut others: Vec<crate::OtherDevice> = self
            .seen
            .iter()
            .filter(|seen| !seen.supported)
            .map(|seen| {
                let aquaero4 = seen.aquaero4.as_ref();
                let source = if aquaero4.is_some() && !seen.serial.is_empty() {
                    Some(coldplate_engine::readings::Family::AQUAERO_4.source(&seen.serial))
                } else {
                    coldplate_engine::readings::Source::of(seen.product, &seen.serial)
                };
                let copies = self
                    .seen
                    .iter()
                    .filter(|device| device.product == seen.product)
                    .count();
                let identity = device_key(seen);
                let aquaero = seen.product == coldplate_proto::aquaero::USB_PRODUCT_ID;
                let status = seen.aquaero.or(seen.aquaero_monitor).filter(|_| aquaero);
                let family = devices::legacy(seen.product, &seen.name)
                    .filter(|_| !seen.kind.is_empty() || devices::lookup(seen.product).is_some());
                let mut name = if aquaero {
                    status
                        .and_then(|s| coldplate_proto::aquaero::Model::from_hardware(s.hardware))
                        .map_or("aquaero", |model| model.name())
                        .to_owned()
                } else if let Some(model) = family
                    && seen.usb_port.is_empty()
                {
                    if seen.name == trf("Device {0}", &[&format!("{:04x}", seen.product)]) {
                        model.name.to_owned()
                    } else {
                        devices::shown_name(seen.product, &seen.name)
                    }
                } else {
                    seen.name.clone()
                };
                if aquaero && copies > 1 && !seen.serial.is_empty() {
                    name =
                        coldplate_engine::readings::Source::aquaero_usb(&seen.serial, &name).name;
                }
                let mut prefix = String::new();
                let mut folder = String::new();
                if let Some(source) = source {
                    if seen.product == coldplate_proto::quadro::USB_PRODUCT_ID && copies > 1 {
                        name.clone_from(&source.name);
                    }
                    prefix = format!("host/{}", source.prefix);
                    folder = if aquaero
                        && self
                            .aquaero_readings(&seen.serial, &prefix)
                            .iter()
                            .any(|(_, info)| info.id.starts_with("host/aquaero/"))
                    {
                        coldplate_engine::aquaero::folder_name()
                    } else {
                        source.folder
                    };
                } else if let Some(sensors) = &seen.hwmon {
                    if !sensors.chip.is_empty() {
                        folder = tr("Mainboard");
                        prefix = format!("host/{}/", sensors.chip);
                    }
                    if copies > 1 && seen.usb_port.is_empty() {
                        let code = match coldplate_engine::host::chip_code(&sensors.chip) {
                            Some((_, code)) => code.to_owned(),
                            None if !sensors.port.is_empty() => sensors.port.clone(),
                            None => format!(
                                "{:08x}",
                                coldplate_ipc::short_hash(if seen.serial.is_empty() {
                                    &identity
                                } else {
                                    &seen.serial
                                })
                            ),
                        };
                        name = match seen.product {
                            coldplate_proto::aquastream::USB_PRODUCT_ID => {
                                format!("ULTIMATE {code}")
                            }
                            coldplate_proto::aquastream_xt::USB_PRODUCT_ID => format!("XT {code}"),
                            _ => format!("{name} {code}"),
                        };
                    }
                }
                let usb_id = format!("0c70:{:04x}", seen.product);
                let readable = seen.hwmon.is_some()
                    || aquaero4.is_some()
                    || !prefix.is_empty()
                    || matches!(
                        seen.product,
                        coldplate_proto::farbwerk360::USB_PRODUCT_ID
                            | coldplate_proto::aquastream_xt::USB_PRODUCT_ID
                    );
                let pages: Vec<crate::DevicePage> = device_pages(seen.product)
                    .iter()
                    .map(|(view, page)| crate::DevicePage {
                        view: *view,
                        name: tr(page).into(),
                        kind: page_kind(page),
                        request: devices::lookup(seen.product)
                            .map(|known| format!("{} · {page}", known.name))
                            .unwrap_or_default()
                            .into(),
                    })
                    .collect();
                crate::OtherDevice {
                    readable,
                    expandable: readable
                        || pages
                            .iter()
                            .any(|page| page.view == crate::DeviceView::Missing),
                    pages: pages.as_slice().into(),
                    aquaero,
                    aquaero4: aquaero4.is_some(),
                    aquaero4_timer: aquaero4
                        .filter(|_| seen.reading.is_empty())
                        .and_then(|status| status.timer.as_ref())
                        .map(super::aquaero4_timer::page)
                        .unwrap_or_default(),
                    aquaero4_alarms: aquaero4
                        .filter(|_| seen.reading.is_empty())
                        .and_then(|status| self.aquaero4_alarms(&prefix, status))
                        .unwrap_or_default(),
                    aquaero4_page: aquaero4
                        .map(|status| self.aquaero4_page(&prefix, status))
                        .unwrap_or_default(),
                    aquaero_monitor: seen.aquaero_monitor.is_some(),
                    aquaero_read_only: seen.aquaero_monitor.is_some() && seen.aquaero_read_only,
                    firmware: status
                        .map(|s| s.firmware.to_string())
                        .or_else(|| aquaero4.map(|s| s.firmware.clone()))
                        .unwrap_or_default()
                        .into(),
                    hardware: status
                        .map(|s| s.hardware.to_string())
                        .or_else(|| aquaero4.map(|s| s.hardware.clone()))
                        .unwrap_or_default()
                        .into(),
                    expanded: previous
                        .iter()
                        .any(|d| d.expanded && d.usb_id == usb_id && d.identity == identity)
                        || (!previous
                            .iter()
                            .any(|d| d.usb_id == usb_id && d.identity == identity)
                            && self.restart_note.as_ref().is_some_and(|note| {
                                note.groups
                                    .iter()
                                    .any(|(u, i)| *u == usb_id && *i == identity)
                            })),
                    d5next: seen.product == coldplate_proto::d5next::USB_PRODUCT_ID,
                    aquastream: matches!(
                        seen.product,
                        coldplate_proto::aquastream::USB_PRODUCT_ID
                            | coldplate_proto::aquastream_xt::USB_PRODUCT_ID
                    ),
                    xt: seen.product == coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
                    flow_meter: seen.product == coldplate_proto::highflow_usb::USB_PRODUCT_ID
                        && coldplate_proto::highflow_usb::is_flow_meter(&seen.name),
                    ampinel: seen.product == coldplate_proto::ampinel::USB_PRODUCT_ID,
                    poweradjust: seen.product == coldplate_proto::poweradjust3::USB_PRODUCT_ID,
                    leakshield: seen.product == coldplate_proto::leakshield::USB_PRODUCT_ID,
                    usb_problem: seen
                        .hwmon
                        .as_ref()
                        .map(|linux| linux.usb_problem.as_str())
                        .unwrap_or_default()
                        .into(),
                    quadro: seen.product == coldplate_proto::quadro::USB_PRODUCT_ID,
                    farbwerk_usb: seen.product == coldplate_proto::farbwerk_usb::USB_PRODUCT_ID,
                    farbwerk: seen.product == coldplate_proto::farbwerk360::USB_PRODUCT_ID,
                    highflow: seen.product == coldplate_proto::highflow::USB_PRODUCT_ID,
                    hwmon: seen.hwmon.is_some(),
                    identity: identity.into(),
                    name: name.into(),
                    kind: family
                        .map_or_else(|| seen.kind.clone(), |model| tr(model.kind))
                        .into(),
                    usb_family: family.map_or("", |model| model.name).into(),
                    usb_port: seen.usb_port.as_str().into(),
                    usb_id: usb_id.into(),
                    serial: seen.serial.as_str().into(),
                    kernel_driver: seen.kernel_driver,
                    unreachable: seen.unreachable,
                    several: copies > 1,
                    note: other_note(seen, &self.seen).into(),
                    prefix: prefix.into(),
                    folder: folder.into(),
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
                            | crate::DeviceView::Display
                            | crate::DeviceView::Profiles
                    ))
                    || (device.aquaero4
                        && matches!(
                            view,
                            crate::DeviceView::Alarms
                                | crate::DeviceView::Timer
                                | crate::DeviceView::Aquabus
                                | crate::DeviceView::Profiles
                        ))
                    || (device.aquaero
                        && device.expanded
                        && matches!(view, crate::DeviceView::Alarms | crate::DeviceView::Timer))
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
                    || view == crate::DeviceView::Timer
                    || (view == crate::DeviceView::Controllers
                        && !device.aquaero
                        && !device.aquaero4)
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
                        | crate::DeviceView::Profiles
                        | crate::DeviceView::Alarms
                        | crate::DeviceView::Standby
                        | crate::DeviceView::Aquabus
                        | crate::DeviceView::UsbCurrent
                ) || (matches!(view, crate::DeviceView::Rgbpx | crate::DeviceView::Names)
                    && device.highflow)
                {
                    if device.expanded && device.highflow {
                        view
                    } else {
                        crate::DeviceView::Details
                    }
                } else if (device.hwmon || device.aquaero4)
                    && matches!(view, crate::DeviceView::Fans | crate::DeviceView::Sensors)
                {
                    crate::DeviceView::Sensors
                } else if device.expanded
                    && !device.hwmon
                    && (!matches!(view, crate::DeviceView::Names | crate::DeviceView::Rgbpx)
                        || device.quadro
                        || (device.aquaero && view == crate::DeviceView::Names))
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
