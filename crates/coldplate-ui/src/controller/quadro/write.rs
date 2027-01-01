use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{
    AquabusReview, NameChange, Target, changes, changes_animation, preview, restore_previous,
};
use coldplate_ipc::{Request, SettingChange, hex};
use coldplate_proto::quadro::{Fan, Names, Setting, Settings};
use slint::{ComponentHandle, ModelRc};

use super::super::{Awaiting, Controller};
use super::{Edit, lighting};
use crate::{App, DeviceView};

/// The Windows software also waits about this long after the last change.
const PAUSE: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(super) enum Step {
    Settings {
        edit: Edit,
        changes: Vec<SettingChange>,
        allow_low: bool,
        aquabus_review: Option<AquabusReview>,
        /// The service takes this change only by itself.
        alone: bool,
    },
    Names {
        edit: Edit<Names>,
        changes: Vec<NameChange>,
    },
}

/// The number of the last read or write of each part. The next change has to name it.
#[derive(Default, Clone, Copy)]
pub(super) struct Reads {
    pub settings: Option<u32>,
    pub names: Option<u32>,
}

impl Reads {
    fn of(&mut self, step: &Step) -> &mut Option<u32> {
        match step {
            Step::Settings { .. } => &mut self.settings,
            Step::Names { .. } => &mut self.names,
        }
    }
}

/// Changes that are saved together are undone together, as in the service.
struct Undo {
    /// The settings before the first of them.
    first: Settings,
    before: Settings,
    after: Settings,
}

impl Undo {
    fn of(edit: &Edit) -> Self {
        Self {
            first: edit.before.clone(),
            before: edit.before.clone(),
            after: edit.after.clone(),
        }
    }

    /// An undo can itself be undone.
    fn then(self, after: &Settings) -> Self {
        let before = if *after == self.first {
            self.after
        } else {
            self.first.clone()
        };
        Self {
            first: self.first,
            before,
            after: after.clone(),
        }
    }
}

/// The changes one QUADRO has not saved yet.
pub(super) struct Writes {
    pub target: Target,
    reads: Reads,
    /// Oldest first. A read before a write stands here with its own number.
    sent: VecDeque<(u32, Step)>,
    checking: Option<u32>,
    /// The service takes another change before it saves the ones it has.
    more: bool,
    steps: VecDeque<Step>,
    undo: Option<Undo>,
}

impl Writes {
    fn new(target: Target, reads: Reads) -> Self {
        Self {
            target,
            reads,
            sent: VecDeque::new(),
            checking: None,
            more: false,
            steps: VecDeque::new(),
            undo: None,
        }
    }

    fn latest(&self) -> impl Iterator<Item = &Step> {
        let sent = self.sent.iter().map(|(_, step)| step);
        sent.chain(&self.steps).rev()
    }

    /// The settings once all these changes are made.
    pub(super) fn settings(&self) -> Option<&Settings> {
        self.latest().find_map(|step| match step {
            Step::Settings { edit, .. } => Some(&edit.after),
            Step::Names { .. } => None,
        })
    }

    pub(super) fn names(&self) -> Option<&Names> {
        self.latest().find_map(|step| match step {
            Step::Names { edit, .. } => Some(&edit.after),
            Step::Settings { .. } => None,
        })
    }

    pub(super) fn asks(&self, query: u32) -> bool {
        self.checking == Some(query) || self.sent.iter().any(|(number, _)| *number == query)
    }

    fn free_for(&self, step: &Step) -> bool {
        let several = self.more && matches!(step, Step::Settings { .. });
        self.checking.is_none() && (self.sent.is_empty() || several)
    }

    /// Whether the last change still waits here.
    fn holds_back(&self) -> bool {
        self.steps.len() > usize::from(self.checking.is_some())
            && matches!(self.steps.back(), Some(Step::Settings { .. }))
    }

    fn take_back(&mut self) -> Option<Edit> {
        if !self.holds_back() {
            return None;
        }
        match self.steps.pop_back()? {
            Step::Settings { edit, .. } => Some(edit),
            Step::Names { .. } => None,
        }
    }

    fn add(&mut self, step: Step) {
        if let (
            Some(Step::Settings {
                edit: waiting,
                alone: false,
                ..
            }),
            Step::Settings {
                edit, alone: false, ..
            },
        ) = (self.steps.back(), &step)
        {
            let edit = Edit {
                before: waiting.before.clone(),
                after: edit.after.clone(),
            };
            if edit.before == edit.after {
                self.steps.pop_back();
                return;
            }
            let changes = changes(&edit.before, &edit.after);
            if let Ok(review) = preview(&edit.before, &changes) {
                self.steps.pop_back();
                self.steps.push_back(Step::Settings {
                    edit,
                    changes,
                    allow_low: review.low,
                    aquabus_review: None,
                    alone: false,
                });
                return;
            }
        }
        self.steps.push_back(step);
    }
}

impl Controller {
    fn quadro_place(&self) -> Option<usize> {
        let target = self.quadro.target.as_ref()?;
        self.quadro
            .writes
            .iter()
            .position(|writes| writes.target.serial == target.serial)
    }

    pub(super) fn quadro_writes(&self) -> Option<&Writes> {
        self.quadro_place().map(|place| &self.quadro.writes[place])
    }

    /// The pair a single undo goes back over, while the QUADRO still has the later one.
    pub(super) fn kept_quadro(&self) -> Option<&Settings> {
        let current = &self.quadro.edit.as_ref()?.before;
        let (before, after) = match self.quadro_writes() {
            Some(writes) => writes
                .undo
                .as_ref()
                .map(|undo| (&undo.before, &undo.after))?,
            None => {
                let kept = self.quadro.undo.get(self.quadro.target.as_ref()?)?;
                (&kept.before, &kept.after)
            }
        };
        (after == current).then_some(before)
    }

    /// How a change goes to the service, or why it cannot.
    pub(super) fn quadro_step(&self, app: &App, edit: &Edit) -> Result<Step, String> {
        let Edit { before, after } = edit;
        let update_lighting = || tr("Update the Coldplate service to change QUADRO lighting.");
        let review = AquabusReview {
            from: before.aquabus_address(),
            to: after.aquabus_address(),
        };
        if review.from != review.to {
            if !app.get_can_edit_quadro_aquabus() {
                return Err(tr(
                    "Update the Coldplate service to change the aquabus address.",
                ));
            }
            if review.apply(before)? != *after {
                return Err(tr("Change the aquabus address separately."));
            }
            return Ok(Step::Settings {
                edit: edit.clone(),
                changes: vec![review.change()],
                allow_low: false,
                aquabus_review: Some(review),
                alone: true,
            });
        }
        if let Some(led) = lighting::changed_slot(edit) {
            let changes = lighting::slot_changes(app, before, after, self.kept_quadro())
                .ok_or_else(|| lighting::slot_problem(app, edit, led))?;
            return Ok(Step::Settings {
                edit: edit.clone(),
                changes,
                allow_low: false,
                aquabus_review: None,
                alone: true,
            });
        }
        let lights = before
            .differences(after)
            .iter()
            .any(|d| d.setting.is_lighting());
        if (lights && !app.get_can_light_quadro())
            || (!app.get_can_edit_quadro_effects() && changes_animation(before, after))
        {
            return Err(update_lighting());
        }
        let changes = changes(before, after);
        let review = preview(before, &changes)?;
        if review.settings != *after {
            return Err(update_lighting());
        }
        Ok(Step::Settings {
            edit: edit.clone(),
            changes,
            allow_low: review.low,
            aquabus_review: None,
            alone: false,
        })
    }

    /// Shows a changed setting and writes it once no further change follows.
    pub(super) fn write_soon(&mut self, app: &App) {
        self.show_setup(app);
        self.write_later();
    }

    pub(super) fn write_later(&self) {
        let window = self.window.clone();
        self.quadro
            .pause
            .start(slint::TimerMode::SingleShot, PAUSE, move || {
                if let Some(window) = window.upgrade() {
                    window.global::<App>().invoke_apply_setup();
                }
            });
    }

    pub(super) fn write_now(&mut self, app: &App) {
        self.quadro.pause.stop();
        self.queue_names(app);
        // The page shows why a setting cannot be sent.
        let _ = self.queue_settings_step(app);
        self.show_setup(app);
        self.send_quadro();
    }

    pub(in crate::controller) fn apply_setup(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.write_now(&window.global::<App>());
    }

    /// Whether the page holds a change that is not queued yet.
    fn unsent_on_page(&self) -> bool {
        let edit = self.quadro.edit.as_ref();
        edit.is_some_and(|edit| edit.before != edit.after) || self.typed_name()
    }

    /// A change is made for one profile. It does not go to another one.
    fn drop_outdated(&mut self) {
        let mut devices = BTreeSet::new();
        let page = self.quadro.target.as_ref();
        if let Some(target) = page.filter(|target| self.outdated(target))
            && self.unsent_on_page()
        {
            devices.insert(target.serial.clone());
            self.quadro.edit = None;
            self.quadro.names = None;
        }
        for place in (0..self.quadro.writes.len()).rev() {
            let writes = &self.quadro.writes[place];
            if writes.steps.is_empty() || !self.outdated(&writes.target) {
                continue;
            }
            devices.insert(writes.target.serial.clone());
            let writes = &mut self.quadro.writes[place];
            writes.steps.clear();
            writes.checking = None;
            if writes.sent.is_empty() {
                self.quadro.writes.remove(place);
            }
        }
        for serial in devices {
            self.quadro.lost = true;
            self.dropped_edit(&Source::quadro(&serial).name);
        }
    }

    fn outdated(&self, target: &Target) -> bool {
        let prefix = format!("host/{}", Source::quadro(&target.serial).prefix);
        self.quadro_version(&prefix)
            .is_some_and(|now| now != (target.firmware, target.profile))
    }

    /// Hands over what the page still holds, before it shows something else.
    pub(super) fn settle_quadro(&mut self) {
        self.quadro.pause.stop();
        let (Some(_), Some(window)) = (&self.quadro.target, self.window.upgrade()) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_service_connected() {
            return;
        }
        self.drop_outdated();
        self.queue_names(&app);
        let setting = self.queue_settings_step(&app).err();
        let problem = setting.or_else(|| self.refused_name());
        self.send_quadro();
        if let (Some(mut message), Some(target)) = (problem, &self.quadro.target) {
            add_unsent(&mut message);
            self.quadro_problem(&target.serial.clone(), &message);
            self.quadro.edit = None;
            self.quadro.names = None;
        }
    }

    fn queue_settings_step(&mut self, app: &App) -> Result<(), String> {
        let Some(edit) = self
            .quadro
            .edit
            .as_ref()
            .filter(|edit| edit.before != edit.after)
        else {
            return Ok(());
        };
        let step = self.quadro_step(app, edit)?;
        self.queue_step(step);
        Ok(())
    }

    /// The page shows the change as made. A refusal reads the QUADRO again.
    pub(super) fn queue_step(&mut self, step: Step) {
        let Some(target) = self.quadro.target.clone() else {
            return;
        };
        match &step {
            Step::Settings { edit, .. } => {
                self.keep_chart_maxima(&target, &edit.after);
                self.quadro.edit = Some(Edit::unchanged(&edit.after));
            }
            Step::Names { edit, .. } => self.quadro.names = Some(edit.after.clone()),
        }
        let place = self.quadro_place().unwrap_or_else(|| {
            let writes = Writes::new(target, self.quadro.reads);
            self.quadro.writes.push(writes);
            self.quadro.writes.len() - 1
        });
        self.quadro.writes[place].add(step);
    }

    pub(super) fn send_quadro(&mut self) {
        self.drop_outdated();
        for place in 0..self.quadro.writes.len() {
            loop {
                let writes = &mut self.quadro.writes[place];
                if !writes
                    .steps
                    .front()
                    .is_some_and(|step| writes.free_for(step))
                {
                    break;
                }
                let Some(step) = writes.steps.pop_front() else {
                    break;
                };
                let query = self.quadro.last.wrapping_add(1);
                self.quadro.last = query;
                let writes = &mut self.quadro.writes[place];
                let serial = writes.target.serial.clone();
                let read = writes.reads.of(&step).take();
                let awaiting = match step {
                    Step::Settings { .. } => Awaiting::Quadro(query),
                    Step::Names { .. } => Awaiting::QuadroNames(query),
                };
                let request = match (&step, read) {
                    (Step::Settings { .. }, None) => Request::ReadQuadroSettings { serial, query },
                    (Step::Names { .. }, None) => Request::ReadQuadroNames { serial, query },
                    (
                        Step::Settings {
                            changes,
                            allow_low,
                            aquabus_review,
                            ..
                        },
                        Some(read),
                    ) => Request::ApplyQuadroSettings {
                        serial,
                        read,
                        query,
                        changes: changes.clone(),
                        allow_low: *allow_low,
                        aquabus_review: *aquabus_review,
                    },
                    (Step::Names { changes, .. }, Some(read)) => Request::ApplyQuadroNames {
                        serial,
                        read,
                        query,
                        changes: changes.clone(),
                    },
                };
                if read.is_none() {
                    writes.checking = Some(query);
                    writes.steps.push_front(step);
                } else {
                    if let Step::Settings { edit, .. } = &step {
                        writes.reads.settings = Some(query);
                        writes.undo = Some(match writes.undo.take() {
                            Some(undo) if !writes.sent.is_empty() => undo.then(&edit.after),
                            _ => Undo::of(edit),
                        });
                    }
                    writes.more = false;
                    writes.sent.push_back((query, step));
                }
                self.send(request, awaiting);
            }
        }
        self.show_quadro_state();
    }

    pub(super) fn show_quadro_state(&self) {
        if self.quadro.target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_saving_setup(self.quadro_writes().is_some());
            if self.quadro.view != Some(DeviceView::Names) {
                app.set_can_restore_setup(self.can_undo_quadro(&app));
            }
        }
    }

    /// Whether leaving now would lose a change the QUADRO does not have yet.
    pub fn quadro_change_waits(&self) -> bool {
        self.quadro
            .writes
            .iter()
            .any(|writes| !writes.steps.is_empty() || !(writes.more || writes.sent.is_empty()))
    }

    /// Hands over everything before the window closes. Closing again gives up on it.
    pub fn finish_quadro(&mut self) -> bool {
        let gave_up = std::mem::take(&mut self.quadro.gave_up);
        if gave_up && self.quadro_change_waits() && !self.unsent_on_page() {
            return true;
        }
        self.quadro.lost = false;
        self.settle_quadro();
        if self.quadro.lost && !self.quadro_change_waits() {
            self.read_quadro();
        }
        false
    }

    /// Whether the window has to stay open, because the person has not seen yet that a change is lost.
    pub fn quadro_change_lost(&mut self) -> bool {
        let waiting = |writes: &&Writes| !writes.steps.is_empty() || !writes.sent.is_empty();
        if self.quadro_change_waits()
            && let Some(writes) = self.quadro.writes.iter().find(waiting)
        {
            let serial = writes.target.serial.clone();
            self.quadro.gave_up = true;
            let message = tr("The last change is not saved yet. Close again to leave without it.");
            self.quadro_problem(&serial, &message);
        }
        std::mem::take(&mut self.quadro.lost)
    }

    fn quadro_problem(&mut self, serial: &str, message: &str) {
        self.quadro.lost = true;
        self.problem(&trf("{0}: {1}", &[&Source::quadro(serial).name, &message]));
    }

    pub(in crate::controller) fn quadro_failed(&mut self, query: u32, mut message: String) {
        if let Some(place) = self.quadro.writes.iter().position(|w| w.asks(query)) {
            let typed = self.unsent_on_page();
            let writes = self.quadro.writes.remove(place);
            let shown = self
                .quadro
                .target
                .as_ref()
                .is_some_and(|target| target.serial == writes.target.serial);
            if (shown && typed) || writes.steps.len() > usize::from(writes.checking.is_some()) {
                add_unsent(&mut message);
            }
            self.quadro_problem(&writes.target.serial, &message);
            if shown {
                self.quadro.edit = None;
                self.quadro.names = None;
                self.read_quadro();
            }
            return;
        }
        if self.quadro.query != query || self.quadro.target.is_none() {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            self.quadro.edit = None;
            self.quadro.comparison = None;
            if self.quadro.view == Some(DeviceView::Names) {
                self.quadro.names = None;
                app.set_channel_names(ModelRc::default());
            }
            app.set_reading_setup(false);
            self.offer_quadro_copy(&app, None);
            app.set_setup_error("".into());
            app.set_fan_setups(ModelRc::default());
            app.set_fan_inputs(ModelRc::default());
            app.set_setup_problem(message.into());
        }
    }

    pub(in crate::controller) fn quadro_written(&mut self, query: u32, more: bool) {
        if let Some(writes) = self.quadro.writes.iter_mut().find(|writes| {
            writes
                .sent
                .back()
                .is_some_and(|(number, _)| *number == query)
        }) {
            writes.more = more;
            self.send_quadro();
        }
    }

    /// Whether the answer belonged to a change and is dealt with.
    pub(super) fn quadro_answered(&mut self, serial: &str, query: u32, found: &Found) -> bool {
        let Some(place) = self
            .quadro
            .writes
            .iter()
            .position(|writes| writes.target.serial == serial && writes.asks(query))
        else {
            return false;
        };
        let writes = &mut self.quadro.writes[place];
        if writes.checking == Some(query) {
            let next = writes.steps.front();
            if next.is_some_and(|step| found.is_other_than(step)) {
                let message =
                    tr("The settings or names of the QUADRO have changed in the meantime.");
                self.quadro_failed(query, message);
                return true;
            }
            writes.checking = None;
            match found {
                Found::Settings(..) => writes.reads.settings = Some(query),
                Found::Names(..) => writes.reads.names = Some(query),
            }
            if writes.steps.is_empty() && writes.sent.is_empty() {
                let settled = self.quadro.writes.remove(place);
                if self.quadro.target.as_ref() == Some(&settled.target) {
                    self.quadro.reads = settled.reads;
                }
                self.quadro_changed(serial);
            }
            self.send_quadro();
            return true;
        }
        if !writes
            .sent
            .iter()
            .any(|(number, step)| *number == query && found.is_after(step))
        {
            let message = tr("The QUADRO read-back differs from the change. Check the settings.");
            self.quadro_failed(query, message);
            return true;
        }
        while writes
            .sent
            .pop_front()
            .is_some_and(|(number, _)| number != query)
        {}
        let target = writes.target.clone();
        match found {
            Found::Settings(after, before) => {
                writes.reads.names = None;
                if let Some((_, Step::Settings { edit, .. })) = writes.sent.back() {
                    writes.undo = Some(Undo::of(&Edit {
                        before: after.clone(),
                        after: edit.after.clone(),
                    }));
                } else {
                    writes.reads.settings = Some(query);
                    let kept = writes.undo.take().map(|undo| undo.before);
                    if let Some(before) = before.clone().or(kept) {
                        let after = after.clone();
                        self.quadro.undo.insert(target, Edit { before, after });
                    }
                }
            }
            Found::Names(after, before) => {
                writes.reads = Reads {
                    settings: None,
                    names: Some(query),
                };
                if let Some(before) = before.clone() {
                    let after = after.clone();
                    self.quadro
                        .previous_names
                        .insert(target, Edit { before, after });
                }
            }
        }
        let writes = &self.quadro.writes[place];
        let reads = writes.reads;
        if writes.sent.is_empty() && writes.steps.is_empty() {
            self.quadro.writes.remove(place);
        }
        if self
            .quadro
            .target
            .as_ref()
            .is_some_and(|target| target.serial == serial)
        {
            self.quadro.reads = reads;
            if let Some(window) = self.window.upgrade() {
                let app = window.global::<App>();
                self.show_names();
                self.show_setup(&app);
                if self.quadro_writes().is_none() {
                    app.set_saved_setup(!self.unsent_on_page());
                    self.read_missing(&app);
                }
            }
        }
        self.refresh_quick_view();
        self.refresh_elements();
        self.send_quadro();
        true
    }

    fn keep_chart_maxima(&mut self, target: &Target, settings: &Settings) {
        let prefix = Source::quadro(&target.serial).prefix;
        for fan in Fan::all() {
            let id = format!("host/{prefix}fan{}/speed", fan.number());
            let maximum = settings.get(Setting::ChartMaximumSpeed(fan));
            self.quadro
                .chart_maxima
                .insert(id, (target.clone(), maximum));
        }
    }

    pub(in crate::controller) fn quadro_arrived(
        &mut self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        previous: Option<String>,
    ) {
        let settings =
            |text: String| hex::decode(&text).and_then(|bytes| Settings::from_report(&bytes).ok());
        let parsed = report.and_then(|text| {
            settings(text)
                .ok_or_else(|| tr("The service sent settings this version does not understand."))
        });
        let arrived = match parsed {
            Err(problem) => return self.quadro_failed(query, problem),
            Ok(arrived) => arrived,
        };
        let previous = previous.and_then(settings);
        let found = Found::Settings(arrived.clone(), previous.clone());
        if self.quadro_answered(serial, query, &found) {
            return;
        }
        let Some(target) = self
            .quadro
            .target
            .clone()
            .filter(|t| t.serial == serial && query == self.quadro.query)
        else {
            return;
        };
        if self.quadro.view == Some(DeviceView::Names) || self.quadro.edit.is_some() {
            return;
        }
        self.quadro.reads.settings = Some(query);
        self.keep_chart_maxima(&target, &arrived);
        self.refresh_other_readings();
        self.refresh_quick_view();
        self.refresh_elements();
        if let Some(before) = previous {
            let after = arrived.clone();
            self.quadro.undo.insert(target, Edit { before, after });
        }
        self.quadro.edit = Some(Edit::unchanged(&arrived));
        self.quadro.flow_small_fittings = false;
        self.quadro.flow_other = false;
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_reading_setup(false);
            app.set_setup_session(query as i32);
            self.show_setup(&app);
            self.show_quadro_comparison();
        }
    }

    /// The step back to the settings before the last change, where this page offers it.
    fn undo_step(&self, app: &App) -> Option<Step> {
        let target = self.quadro.target.as_ref()?;
        let current = &self.quadro.edit.as_ref()?.before;
        let to = |after: &Settings| Edit {
            before: current.clone(),
            after: after.clone(),
        };
        let view = self.quadro.view?;
        if let Some(before) = self.kept_quadro() {
            let edit = to(before);
            let differences = before.differences(current);
            let lights = lighting::changed_slot(&edit).is_some()
                || differences.iter().any(|d| d.setting.is_lighting());
            let others = differences.iter().any(|d| !d.setting.is_lighting());
            let here = match view {
                DeviceView::Rgbpx => lights,
                DeviceView::Details => true,
                _ => others,
            };
            if !here {
                return None;
            }
            return match self.quadro_step(app, &edit) {
                Ok(step) => Some(step),
                Err(_) if app.get_can_set_quadro_effects() => Some(Step::Settings {
                    edit,
                    changes: restore_previous(),
                    allow_low: true,
                    aquabus_review: None,
                    alone: true,
                }),
                Err(_) => None,
            };
        }
        let folder = self.data_folder.as_ref().filter(|_| !target.demo)?;
        let copy = |target: &Target| {
            coldplate_ipc::quadro::read_file(&target.last_copy(&folder.join("before-write"))).ok()
        };
        let saved = match view {
            DeviceView::Details => target.previous_address(&copy(target)?, current),
            DeviceView::Rgbpx => target.previous_slot(&copy(target)?, current),
            _ => None,
        }?;
        self.quadro_step(app, &to(&saved)).ok()
    }

    pub(super) fn can_undo_quadro(&self, app: &App) -> bool {
        self.quadro
            .edit
            .as_ref()
            .is_some_and(|edit| edit.before != edit.after)
            || self.quadro_writes().is_some_and(Writes::holds_back)
            || self.undo_step(app).is_some()
    }

    pub(in crate::controller) fn restore_setup(&mut self, undo: bool) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !undo {
            self.quadro.comparison = None;
            app.set_setup_comparison("".into());
            app.set_setup_differences(ModelRc::default());
            self.offer_quadro_copy(&app, None);
            app.set_setup_file("".into());
            return;
        }
        if self.quadro.view == Some(DeviceView::Names) {
            return self.undo_names(&app);
        }
        if self.quadro.comparison.is_some() || !app.get_can_edit_setup() {
            return;
        }
        self.quadro.flow_small_fittings = false;
        self.quadro.flow_other = false;
        if let Some(edit) = &mut self.quadro.edit
            && edit.before != edit.after
        {
            edit.after = edit.before.clone();
            return self.show_setup(&app);
        }
        if let Some(place) = self.quadro_place()
            && let Some(edit) = self.quadro.writes[place].take_back()
        {
            self.quadro.edit = Some(Edit::unchanged(&edit.before));
            return self.show_setup(&app);
        }
        let Some(step) = self.undo_step(&app) else {
            return;
        };
        if let Step::Settings { edit, .. } = &step
            && let Some(led) = lighting::changed_slot(edit)
        {
            app.set_light_index(led.index() as i32);
        }
        self.queue_step(step);
        self.show_setup(&app);
        self.send_quadro();
    }
}

/// A report from the QUADRO, with what the service kept from before its last change.
pub(super) enum Found {
    Settings(Settings, Option<Settings>),
    Names(Names, Option<Names>),
}

impl Found {
    /// Not what the change starts from.
    fn is_other_than(&self, step: &Step) -> bool {
        match (self, step) {
            (Self::Settings(found, _), Step::Settings { edit, .. }) => edit.before != *found,
            (Self::Names(found, _), Step::Names { edit, .. }) => edit.before != *found,
            _ => false,
        }
    }

    fn is_after(&self, step: &Step) -> bool {
        match (self, step) {
            (Self::Settings(found, _), Step::Settings { edit, .. }) => edit.after == *found,
            (Self::Names(found, _), Step::Names { edit, .. }) => edit.after == *found,
            _ => false,
        }
    }
}

pub(in crate::controller) fn add_unsent(message: &mut String) {
    message.push(' ');
    // i18n: after a failed save; the person had already prepared another change on the same page
    message.push_str(&tr("The next change you prepared was not sent."));
}
