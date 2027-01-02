use std::rc::Rc;
use std::time::{Duration, Instant};

use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::aquaero::{Answer, Control, Mode, Names, Page, Snapshot, Undo, Unit};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::ValueInfo;
use coldplate_proto::aquaero::{Setting, Settings, TemperatureSource, USB_PRODUCT_ID};
use slint::{ComponentHandle, Model, SharedString, VecModel};

use super::{Awaiting, Controller};

mod alarm_list;
mod alarms;
mod backup;
mod controllers;
mod fans;
mod feeds;
mod follow;
mod in_use;
pub(super) mod own_names;
mod show;
mod software;
mod start;
mod stored_names;
mod timers;
use crate::{App, AquaeroRow, AquaeroSetup, DeviceView, OtherDevice, SensorFeed};

use controllers::{control_info, controller_name, controls, entry, stored_controllers};
use fans::{fan_rows, output_row};

#[derive(Default)]
pub(super) struct State {
    pub(super) devices_current: bool,
    selected: Option<Unit>,
    query: u32,
    /// Counts the visits to an aquaero, so a file goes only to the page it was chosen on.
    session: u32,
    /// The number of the first reading of the chosen aquaero while it is under way.
    opening: Option<u32>,
    page: Option<Page>,
    /// The page that is open. Leaving it forgets what was added there without a change.
    view: Option<DeviceView>,
    /// The alarms on the page in their order, also one that is off by now.
    alarms: std::cell::RefCell<Vec<alarm_list::Place>>,
    /// The timers in the same way.
    timers: std::cell::RefCell<Vec<u8>>,
    /// Pages nobody looks at any more whose last changes are not answered.
    left: Vec<Page>,
    pause: slint::Timer,
    /// The reading of the open page failed and goes out again after a pause.
    again: bool,
    /// How many readings of the open page failed in a row.
    failed: u8,
    problem: String,
    /// A change was lost since the window was asked to close.
    lost: bool,
    /// Closing has waited long enough for the last change.
    gave_up: bool,
    pending_file: Option<backup::Settings>,
    offered: Option<backup::Offer>,
    pub(super) feeds: Vec<coldplate_ipc::aquaero::Feeds>,
    pub(super) names: std::collections::BTreeMap<String, Names>,
    stored: stored_names::Stored,
    feed_draft: Option<coldplate_ipc::quadro::Feed>,
    source_readings: Rc<VecModel<SharedString>>,
}

impl State {
    /// The settings on the pages, with every change that is still on its way.
    fn shown(&self) -> Option<&Snapshot> {
        self.page.as_ref().map(Page::shown)
    }

    /// Every setting on the pages. An older service or a read-only aquaero 5 may offer none.
    fn settings(&self) -> Option<&Settings> {
        self.page.as_ref().and_then(Page::settings)
    }

    fn next_query(&mut self) -> u32 {
        self.query = self.query.wrapping_add(1);
        self.query
    }
}

fn name(serial: &str) -> String {
    Source::aquaero_usb(serial, "aquaero").name
}

pub(super) fn slot(id: &str) -> Option<&str> {
    id.strip_prefix("host/aquaero/").or_else(|| {
        let (_, slot) = id.strip_prefix("host/aquaero-usb/")?.split_once('/')?;
        Some(slot)
    })
}

impl Controller {
    pub(super) fn aquaero_readings(&self, serial: &str, prefix: &str) -> Vec<(&str, &ValueInfo)> {
        let devices = || self.seen.iter().filter(|d| d.product == USB_PRODUCT_ID);
        let mut matching = devices().filter(|d| d.serial == serial);
        let Some(device) = matching.next() else {
            return Vec::new();
        };
        if serial.trim().is_empty()
            || device.unreachable
            || !device.reading_problem().is_empty()
            || matching.next().is_some()
        {
            return Vec::new();
        }
        let mut readings = Vec::new();
        let mut aliases = Vec::new();
        let mut shared = device.aquaero_monitor.is_none()
            && device.aquaero_source.is_empty()
            && devices().all(|d| d.serial == serial || !d.reading_problem().is_empty());
        for info in &self.catalogue {
            if let Some(slot) = info.id.strip_prefix(prefix) {
                readings.push((slot, info));
            } else if info.id.starts_with("host/aquaero-usb/") {
                shared = false;
            } else if let Some(slot) = info.id.strip_prefix("host/aquaero/") {
                aliases.push((slot, info));
            }
        }
        if !shared || aliases.iter().map(|r| r.0).eq(readings.iter().map(|r| r.0)) {
            return readings;
        }
        let mut scoped: std::collections::HashMap<_, _> = readings.iter().copied().collect();
        for (slot, info) in &mut aliases {
            if let Some(own) = scoped.remove(*slot) {
                *info = own;
            }
        }
        aliases.extend(
            readings
                .into_iter()
                .filter(|(slot, _)| scoped.contains_key(slot)),
        );
        aliases
    }
}

fn row<const N: usize>(name: String, values: [String; N]) -> AquaeroRow {
    AquaeroRow {
        name: name.into(),
        values: values.map(SharedString::from).as_slice().into(),
    }
}

fn percent(value: u16) -> String {
    if value > 10000 {
        trf("Unknown ({0})", &[&format!("{value:#06x}")])
    } else {
        format!("{} %", f64::from(value) / 100.0)
    }
}

fn celsius(raw: i16) -> String {
    format!("{} °C", f64::from(raw) / 100.0)
}

fn source_label(source: u16, names: &Names) -> String {
    if source == u16::MAX {
        tr("No source")
    } else {
        names.source(source)
    }
}

fn uses_fahrenheit(source: u16, fahrenheit: bool) -> bool {
    fahrenheit
        && matches!(
            TemperatureSource::from_raw(source),
            Some(
                TemperatureSource::Input(_)
                    | TemperatureSource::Expansion(_)
                    | TemperatureSource::Amplifier(_)
            )
        )
}

fn degrees(source: u16, v: i16, fahrenheit: bool) -> String {
    let c = f64::from(v) / 100.0;
    if uses_fahrenheit(source, fahrenheit) {
        format!("{:.2} °F", c * 1.8 + 32.0)
    } else {
        celsius(v)
    }
}

fn shown_hundredths(source: u16, raw: i16, fahrenheit: bool, round: fn(f64) -> f64) -> i32 {
    let value = f64::from(raw);
    if uses_fahrenheit(source, fahrenheit) {
        round(value * 1.8 + 3200.0) as i32
    } else {
        i32::from(raw)
    }
}

fn assigned_slots(snapshot: &Snapshot, follows: impl Fn(Control) -> bool) -> Vec<u8> {
    controls(snapshot)
        .filter(|&(_, c)| follows(c))
        .map(|(slot, _)| slot)
        .collect()
}

fn slot_names(slots: &[u8], own: &Names) -> String {
    let named = |slot: u8| own.own(&format!("fan{slot}")).is_some();
    let mut names: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot <= 4 || named(slot))
        .map(|&slot| match slot {
            1..=4 => own.fan(slot),
            _ => own.reading(&format!("fan{slot}"), trf("aquabus {0}", &[&slot])),
        })
        .collect();
    let bus: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot > 4 && !named(slot))
        .map(u8::to_string)
        .collect();
    if !bus.is_empty() {
        // i18n: {0} lists fan slots, such as "5, 6, 7".
        names.push(trf("aquabus {0}", &[&bus.join(", ")]));
    }
    if names.is_empty() {
        "—".into()
    } else {
        names.join(", ")
    }
}

/// How often a reading of an open page is tried again. Another program may be writing.
const TRIES: u8 = 5;
const TRY_AGAIN: Duration = Duration::from_secs(1);

const NOTICE_AQUAERO: i32 = 4;

impl Controller {
    pub(super) fn disconnect_aquaero(&mut self) {
        self.aquaero.devices_current = false;
        self.aquaero.feeds.clear();
        let mut lost: Vec<String> = (self.aquaero.page.iter())
            .chain(&self.aquaero.left)
            .filter(|page| page.busy())
            .map(|page| name(&page.unit.serial))
            .collect();
        lost.dedup();
        self.aquaero.left.clear();
        self.stored_names_lost();
        self.clear_aquaero();
        self.aquaero.names.clear();
        if !lost.is_empty() {
            self.aquaero.lost = true;
            self.problem(&trf(
                "Lost the connection while saving changes to {0}. Read the controller again and check the live outputs.",
                &[&lost.join(", ")],
            ));
        }
    }

    fn clear_aquaero(&mut self) {
        self.aquaero.pause.stop();
        self.aquaero.session = self.aquaero.session.wrapping_add(1);
        self.aquaero.pending_file = None;
        self.aquaero.offered = None;
        self.aquaero.opening = None;
        self.aquaero.again = false;
        self.aquaero.failed = 0;
        self.aquaero.page = None;
        self.aquaero.problem.clear();
        self.aquaero.feed_draft = None;
        // Sending what waited may have listed them again.
        self.aquaero.alarms.borrow_mut().clear();
        self.aquaero.timers.borrow_mut().clear();
        if self.aquaero.selected.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_aquaero_setup(AquaeroSetup::default());
            app.set_aquaero_feed(SensorFeed::default());
            self.show_aquaero_sources(&app);
            self.close_stored_names();
        }
    }

    /// Sends what waits on the page and keeps the page until everything is answered.
    pub(super) fn leave_aquaero(&mut self) {
        self.settle_aquaero();
        if self.aquaero.again {
            self.send_aquaero();
        }
        self.aquaero
            .left
            .extend(self.aquaero.page.take().filter(Page::busy));
        self.clear_aquaero();
    }

    pub(super) fn follow_aquaero(&mut self, app: &App, selected: Option<&OtherDevice>) {
        if app.get_other_view() != DeviceView::Controllers {
            self.aquaero.feed_draft = None;
        }
        let current = selected
            .filter(|d| {
                self.aquaero.devices_current
                    && d.aquaero
                    && (!d.aquaero_monitor || d.aquaero_read_only)
                    && d.reading.is_empty()
                    && !d.serial.trim().is_empty()
                    && app.get_service_connected()
                    && app.get_can_read_aquaero()
                    && matches!(
                        app.get_other_view(),
                        DeviceView::Fans
                            | DeviceView::Outputs
                            | DeviceView::Controllers
                            | DeviceView::Names
                            | DeviceView::AlarmActions
                            | DeviceView::Alarms
                            | DeviceView::Timer
                    )
            })
            .and_then(|d| {
                self.seen
                    .iter()
                    .find(|s| s.product == USB_PRODUCT_ID && s.serial == d.serial.as_str())
            })
            .and_then(|s| {
                let (status, read_only) = match (s.aquaero, s.aquaero_monitor, s.aquaero_read_only)
                {
                    (Some(status), None, false) => (status, false),
                    (None, Some(status), true) => (status, true),
                    _ => return None,
                };
                Some(Unit {
                    serial: s.serial.clone(),
                    status,
                    profile: s.aquaero_profile,
                    read_only,
                })
            });
        let view = Some(app.get_other_view());
        if self.aquaero.view != view || current != self.aquaero.selected {
            self.aquaero.view = view;
            self.aquaero.alarms.borrow_mut().clear();
            self.show_aquaero_alarm_list(app);
            self.aquaero.timers.borrow_mut().clear();
            self.show_aquaero_timers(app);
        }
        if current != self.aquaero.selected {
            // Another profile opens a new page, and the bar of the old one goes with it.
            let same = (current.iter().zip(&self.aquaero.selected))
                .find(|(new, old)| new.serial == old.serial)
                .map(|(unit, _)| unit.serial.clone());
            let problem = std::mem::take(&mut self.aquaero.problem);
            if let Some(serial) = same
                && self.aquaero.lost
                && !problem.is_empty()
            {
                self.aquaero_problem(&serial, &problem);
            }
            self.leave_aquaero();
            let back = self
                .aquaero
                .left
                .iter()
                .position(|page| Some(&page.unit) == current.as_ref());
            self.aquaero.selected = current;
            self.follow_stored_names(app);
            if let Some(back) = back {
                let mut page = self.aquaero.left.remove(back);
                page.hurried = false;
                self.aquaero.page = Some(page);
                self.wait_aquaero();
                self.show_aquaero();
            } else {
                self.read_aquaero();
            }
        } else {
            self.follow_stored_names(app);
        }
        self.renew_stored_names();
        self.show_aquaero_sources(app);
        self.show_aquaero_alarm_state(app);
        self.show_aquaero_alarm_readings(app);
    }

    fn aquaero_source_value(&self, source: u16) -> Option<f64> {
        let serial = &self.aquaero.selected.as_ref()?.serial;
        let device = Source::aquaero_usb(serial, "aquaero");
        let slot = match TemperatureSource::from_raw(source)? {
            TemperatureSource::Software(n) => format!("soft{n}"),
            TemperatureSource::Input(n) | TemperatureSource::Expansion(n) => format!("temp{n}"),
            TemperatureSource::Virtual(n) => format!("virtual{n}"),
            TemperatureSource::Amplifier(n) => format!("amplifier{n}"),
        };
        self.reading_raw(&format!("host/{}{slot}", device.prefix))
            .filter(|value| (value * 100.0).round() != f64::from(i16::MAX))
    }

    /// Changes settings of the aquaero on the pages. They show at once and go out together after a
    /// short pause. An error leaves everything as it was, and the pages show it.
    fn change_aquaero(&mut self, changes: &[(Setting, i32)]) -> Result<(), String> {
        let result = match &mut self.aquaero.page {
            Some(page) => page.change(changes, Instant::now()),
            None => Err(tr("Read the aquaero settings again.")),
        };
        self.aquaero.problem = result.clone().err().unwrap_or_default();
        self.aquaero.gave_up = false;
        self.aquaero.offered = None;
        self.wait_aquaero();
        self.show_aquaero();
        result
    }

    pub(super) fn set_aquaero(&mut self, name: &str, value: i32) -> SharedString {
        let result = match name.parse() {
            Ok(setting) => self.change_aquaero(&[(setting, value)]),
            Err(unknown) => Err(unknown.to_string()),
        };
        result.err().unwrap_or_default().into()
    }

    pub(super) fn set_aquaero_temperature(
        &mut self,
        name: &str,
        value: i32,
        fahrenheit: bool,
    ) -> SharedString {
        let value = if fahrenheit {
            (f64::from(value - 3200) / 1.8).round() as i32
        } else {
            value
        };
        self.set_aquaero(name, value)
    }

    pub(super) fn undo_aquaero(&mut self) {
        let Some(page) = &mut self.aquaero.page else {
            return;
        };
        match page.undo(Instant::now()) {
            Undo::Nothing => return,
            Undo::TakenBack => {}
            Undo::Send => page.hurried = true,
        }
        self.aquaero.offered = None;
        self.aquaero.problem.clear();
        self.wait_aquaero();
        self.show_aquaero();
    }

    /// Sends what waits, or sees to it that it goes out later.
    fn wait_aquaero(&mut self) {
        self.aquaero.pause.stop();
        let now = Instant::now();
        let due = if self.aquaero.again {
            Some(now + TRY_AGAIN)
        } else {
            self.aquaero.page.as_ref().and_then(|page| page.due(now))
        };
        let Some(due) = due else {
            return;
        };
        if due <= now {
            self.send_aquaero();
            return;
        }
        let window = self.window.clone();
        let mode = slint::TimerMode::SingleShot;
        self.aquaero.pause.start(mode, due - now, move || {
            if let Some(window) = window.upgrade() {
                window.global::<App>().invoke_send_aquaero();
            }
        });
    }

    pub(super) fn send_aquaero(&mut self) {
        if std::mem::take(&mut self.aquaero.again) {
            if let Some(page) = &self.aquaero.page
                && let Some(query) = page.reading
            {
                let serial = page.unit.serial.clone();
                let request = Request::ReadAquaeroSettings { serial, query };
                self.send(request, Awaiting::AquaeroSettings(query));
            }
            return;
        }
        let query = self.aquaero.next_query();
        let request = (self.aquaero.page.as_mut()).and_then(|page| page.send(query));
        if let Some(request) = request {
            self.send(request, Awaiting::AquaeroSettings(query));
            self.show_aquaero();
        }
    }

    /// Sends what waits without the pause, also right after a request that is under way.
    pub(super) fn settle_aquaero(&mut self) {
        if let Some(page) = &mut self.aquaero.page
            && page.holds_back()
        {
            page.hurried = true;
            self.wait_aquaero();
        }
    }

    pub fn aquaero_change_waits(&self) -> bool {
        self.aquaero.page.iter().any(Page::busy) || !self.aquaero.left.is_empty()
    }

    /// Hands over everything before the window closes. Closing again gives up on it.
    pub fn finish_aquaero(&mut self) -> bool {
        if std::mem::take(&mut self.aquaero.gave_up) && self.aquaero_change_waits() {
            return true;
        }
        self.aquaero.lost = false;
        self.settle_aquaero();
        false
    }

    /// Whether the window has to stay open, because the person has not seen yet that a change is lost.
    pub fn aquaero_change_lost(&mut self) -> bool {
        let waits = (self.aquaero.page.iter())
            .chain(&self.aquaero.left)
            .find(|page| page.busy());
        if let Some(page) = waits {
            let serial = page.unit.serial.clone();
            self.aquaero.gave_up = true;
            let message = tr("The last change is not saved yet. Close again to leave without it.");
            self.aquaero_problem(&serial, &message);
        }
        std::mem::take(&mut self.aquaero.lost)
    }

    fn aquaero_problem(&mut self, serial: &str, message: &str) {
        self.aquaero.lost = true;
        self.problem(&trf("{0}: {1}", &[&name(serial), &message]));
    }

    pub(super) fn read_aquaero(&mut self) {
        self.aquaero.problem.clear();
        self.aquaero.offered = None;
        self.request_aquaero();
        self.show_aquaero();
    }

    pub(super) fn aquaero_changed(&mut self, serial: &str) {
        let shown = (self.aquaero.selected.as_ref()).is_some_and(|unit| unit.serial == serial);
        // A write of this window that is under way finds out by itself.
        if shown && !self.aquaero.page.as_ref().is_some_and(Page::is_sent) {
            self.request_aquaero();
            self.show_aquaero();
        }
    }

    fn request_aquaero(&mut self) {
        let Some(unit) = self.aquaero.selected.clone() else {
            return;
        };
        let reading = |page: &Page| page.is_sent() || page.reading.is_some();
        if self.aquaero.opening.is_some() || self.aquaero.page.as_ref().is_some_and(reading) {
            return;
        }
        if self.aquaero.stored.holds_up(&unit) {
            return;
        }
        let names = self.aquaero.stored.wanted();
        if names && self.aquaero.page.as_ref().is_some_and(Page::busy) {
            self.settle_aquaero();
            return;
        }
        let query = self.aquaero.next_query();
        match &mut self.aquaero.page {
            Some(page) => page.reading = Some(query),
            None => self.aquaero.opening = Some(query),
        }
        self.aquaero.pause.stop();
        let serial = unit.serial.clone();
        let request = if names {
            self.aquaero.stored.ask(unit, query, false);
            self.show_stored_names();
            Request::ReadAquaeroNames { serial, query }
        } else {
            Request::ReadAquaeroSettings { serial, query }
        };
        self.send(request, Awaiting::AquaeroSettings(query));
    }

    pub(super) fn aquaero_failure(&mut self, query: u32, problem: String) {
        self.aquaero_result(query, Err(problem));
    }

    pub(super) fn aquaero_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Snapshot, String>,
    ) {
        let asked = (self.aquaero.page.iter())
            .chain(&self.aquaero.left)
            .find(|page| page.asks(query))
            .map(|page| &page.unit)
            .or(self.aquaero.stored.asked(query))
            .or(self.aquaero.selected.as_ref())
            .filter(|unit| unit.serial == serial);
        let Some(unit) = asked else {
            return;
        };
        let read_only = unit.read_only;
        let result = result.and_then(|mut snapshot| {
            if snapshot.status != unit.status {
                return Err(tr("The aquaero changed. Read the settings again."));
            }
            snapshot.writable &= !read_only;
            Ok(snapshot)
        });
        self.aquaero_result(query, result);
    }

    fn aquaero_result(&mut self, query: u32, mut result: Result<Snapshot, String>) {
        if self.stored_names_result(query, &mut result) {
            return;
        }
        if self.aquaero.opening == Some(query) {
            self.aquaero.opening = None;
            match (result, self.aquaero.selected.clone()) {
                (Ok(device), Some(unit)) => {
                    self.aquaero.page = Some(Page::new(unit, query, device));
                }
                (Err(problem), _) => self.aquaero.problem = problem,
                (Ok(_), None) => {}
            }
            self.after_aquaero_answer();
        } else if self.aquaero.page.as_ref().is_some_and(|p| p.asks(query)) {
            self.answer_shown_page(query, result);
            self.after_aquaero_answer();
        } else if let Some(place) = self.aquaero.left.iter().position(|p| p.asks(query)) {
            self.answer_left_page(place, query, result);
        }
    }

    fn answer_shown_page(&mut self, query: u32, result: Result<Snapshot, String>) {
        let Some(page) = &mut self.aquaero.page else {
            return;
        };
        if page.reading == Some(query) {
            match result {
                Ok(device) => {
                    self.aquaero.failed = 0;
                    if let Err(problem) = page.renewed(query, device) {
                        self.aquaero.problem = problem;
                        self.aquaero.lost = true;
                    }
                }
                Err(_) if self.aquaero.failed < TRIES => {
                    self.aquaero.failed += 1;
                    self.aquaero.again = true;
                }
                Err(mut problem) => {
                    self.aquaero.failed = 0;
                    if page.holds_back() {
                        super::quadro::add_unsent(&mut problem);
                        self.aquaero.lost = true;
                    }
                    // Why the last change was refused stays in sight.
                    if self.aquaero.problem.is_empty() {
                        self.aquaero.problem = problem;
                    }
                    self.aquaero.page = None;
                }
            }
            return;
        }
        match page.answered(query, result) {
            Answer::Applied => self.aquaero.problem.clear(),
            Answer::Refused {
                mut problem,
                unsent,
            } => {
                if unsent {
                    super::quadro::add_unsent(&mut problem);
                }
                self.aquaero.lost = true;
                self.note(&problem);
                self.aquaero.problem = problem;
                self.request_aquaero();
            }
        }
    }

    fn answer_left_page(&mut self, place: usize, query: u32, result: Result<Snapshot, String>) {
        let mut page = self.aquaero.left.remove(place);
        let problem = if page.reading == Some(query) {
            let lost = result.map_err(|mut problem| {
                super::quadro::add_unsent(&mut problem);
                problem
            });
            lost.and_then(|device| page.renewed(query, device)).err()
        } else {
            match page.answered(query, result) {
                Answer::Applied => None,
                Answer::Refused {
                    mut problem,
                    unsent,
                } => {
                    if unsent {
                        super::quadro::add_unsent(&mut problem);
                    }
                    Some(problem)
                }
            }
        };
        if let Some(problem) = problem {
            self.aquaero_problem(&page.unit.serial.clone(), &problem);
            return;
        }
        let query = self.aquaero.next_query();
        if let Some(request) = page.send(query) {
            self.aquaero.left.push(page);
            self.send(request, Awaiting::AquaeroSettings(query));
        }
    }

    fn after_aquaero_answer(&mut self) {
        self.wait_aquaero();
        self.renew_stored_names();
        self.check_aquaero_offer();
        if self.aquaero.page.is_some()
            && let Some(file) = self.aquaero.pending_file.take()
            && let Err(message) = self.preview_aquaero_file(file)
        {
            self.problem(&message);
        }
        self.show_aquaero();
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            let selected = usize::try_from(app.get_other_selected()).ok();
            let device = selected.and_then(|at| app.get_other_devices().row_data(at));
            self.show_aquaero_names(&app, device.as_ref());
        }
    }
}
