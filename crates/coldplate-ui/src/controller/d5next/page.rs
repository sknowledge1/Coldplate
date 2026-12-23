use coldplate_ipc::SettingChange;
use coldplate_ipc::d5next::{Edit, PageEdit, Snapshot, alarm_changes, display_changes};
use coldplate_ipc::i18n::tr;
use coldplate_proto::d5next::{AlarmField, DisplayField, Settings};
use slint::ComponentHandle;

use super::super::Controller;
use super::{display, update_for_pages};
use crate::{App, D5Alarms, D5PageChange, D5Setup, DeviceView};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Alarms,
    Display,
}

fn alarm_label(field: AlarmField) -> String {
    match field {
        AlarmField::Buzzer => tr("Sound the buzzer during an alarm"),
        AlarmField::Blink => tr("Flash red during an alarm"),
        AlarmField::Flow => tr("Flow alarm"),
        AlarmField::FlowLimit => tr("Flow alarm limit"),
        AlarmField::FullPump => tr("Run the pump at 100 % during a flow alarm"),
        AlarmField::Coolant => tr("Coolant alarm"),
        AlarmField::CoolantLimit => tr("Coolant alarm limit"),
        AlarmField::Fan => tr("Fan alarm"),
    }
}

fn alarm_row(field: AlarmField, from: i32, to: i32) -> D5PageChange {
    let shown = |raw: i32| if raw != 0 { tr("On") } else { tr("Off") };
    D5PageChange {
        label: alarm_label(field).into(),
        before: shown(from).into(),
        after: shown(to).into(),
        from,
        to,
        temperature: field == AlarmField::CoolantLimit,
        flow: field == AlarmField::FlowLimit,
    }
}

fn weaker_alarms(before: &Settings, after: &Settings) -> bool {
    AlarmField::ALL.into_iter().any(|field| {
        let (was, is) = (field.get(before), field.get(after));
        match field {
            AlarmField::CoolantLimit => is > was,
            _ => is < was,
        }
    })
}

impl Group {
    pub(super) fn of(view: DeviceView) -> Option<Self> {
        match view {
            DeviceView::Alarms => Some(Self::Alarms),
            DeviceView::Display => Some(Self::Display),
            _ => None,
        }
    }

    pub(super) fn editable(self, app: &App) -> bool {
        app.get_can_edit_d5_pages() || (self == Self::Alarms && app.get_can_limit_d5())
    }

    pub(super) fn needs_update(self, app: &App, before: &Settings, after: &Settings) -> bool {
        !app.get_can_edit_d5_pages()
            && self
                .changes(before, after)
                .iter()
                .any(|change| change.name != AlarmField::CoolantLimit.name())
    }

    fn changes(self, before: &Settings, after: &Settings) -> Vec<SettingChange> {
        match self {
            Self::Alarms => alarm_changes(before, after),
            Self::Display => display_changes(before, after),
        }
    }

    pub(super) fn edit(self, read: u32, before: &Settings, after: &Settings) -> Edit {
        let page = PageEdit {
            read,
            changes: self.changes(before, after),
        };
        match self {
            Self::Alarms => Edit::Alarms(page),
            Self::Display => Edit::Display(page),
        }
    }

    fn apply(self, snapshot: &Snapshot, changes: &[SettingChange]) -> Result<Settings, String> {
        match self {
            Self::Alarms => snapshot.alarms(changes),
            Self::Display => snapshot.display(changes),
        }
    }

    fn change(self, draft: &Settings, key: &str, entered: &str) -> Result<Settings, String> {
        if self == Self::Display {
            return display::change(draft, key, entered);
        }
        let value = entered
            .parse()
            .map_err(|_| tr("Read the D5 NEXT settings again."))?;
        draft.with_alarm(AlarmField::named(key)?, value)
    }

    fn undo(self, snapshot: &Snapshot, previous: bool) -> &[SettingChange] {
        match (self, previous) {
            (Self::Alarms, true) => &snapshot.previous_alarms,
            (Self::Alarms, false) => &snapshot.original_alarms,
            (Self::Display, true) => &snapshot.previous_display,
            (Self::Display, false) => &snapshot.original_display,
        }
    }

    pub(super) fn differences(self, before: &Settings, after: &Settings) -> Vec<D5PageChange> {
        match self {
            Self::Alarms => AlarmField::ALL
                .into_iter()
                .map(|field| (field, field.get(before), field.get(after)))
                .filter(|(_, from, to)| from != to)
                .map(|(field, from, to)| alarm_row(field, from, to))
                .collect(),
            Self::Display => DisplayField::all()
                .map(|field| (field, field.get(before), field.get(after)))
                .filter(|(_, from, to)| from != to)
                .map(|(field, from, to)| D5PageChange {
                    label: display::label(field).into(),
                    before: display::value(field, from).into(),
                    after: display::value(field, to).into(),
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn caution(self, before: &Settings, after: &Settings) -> String {
        match self {
            Self::Alarms if weaker_alarms(before, after) => {
                tr("This can delay an alarm or silence it. Check cooling after saving.")
            }
            Self::Alarms => String::new(),
            Self::Display => display::caution(before, after),
        }
    }

    pub(super) fn show(self, setup: &mut D5Setup, before: &Settings, draft: &Settings) {
        setup.page_changes = self.differences(before, draft).as_slice().into();
        setup.page_caution = self.caution(before, draft).into();
        match self {
            Self::Alarms => {
                setup.alarms = D5Alarms {
                    buzzer: draft.alarm_on(AlarmField::Buzzer),
                    blink: draft.alarm_on(AlarmField::Blink),
                    flow: draft.alarm_on(AlarmField::Flow),
                    flow_limit: AlarmField::FlowLimit.get(draft),
                    full_pump: draft.alarm_on(AlarmField::FullPump),
                    coolant: draft.alarm_on(AlarmField::Coolant),
                    coolant_limit: AlarmField::CoolantLimit.get(draft),
                    fan: draft.alarm_on(AlarmField::Fan),
                };
            }
            Self::Display => setup.display = display::rows(draft),
        }
    }

    pub(super) fn open(self, setup: &mut D5Setup, snapshot: &Snapshot, settings: &Settings) {
        self.show(setup, settings, settings);
        setup.page_previous = !self.undo(snapshot, true).is_empty();
        setup.page_original = !self.undo(snapshot, false).is_empty();
    }
}

impl Controller {
    pub(in crate::controller) fn edit_d5_page(&mut self, field: &str, value: &str) {
        let (Some(window), Some(snapshot), Some(draft), Some(group)) = (
            self.window.upgrade(),
            &self.d5.snapshot,
            &mut self.d5.draft,
            self.d5.view.and_then(Group::of),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        if setup.reading
            || !group.editable(&app)
            || self.d5.view != Some(app.get_other_view())
            || (setup.review && field != "back")
        {
            return;
        }
        let Some(before) = snapshot.current() else {
            return;
        };
        let update = match field {
            "discard" => Ok(before.clone()),
            "previous" | "original" => {
                group.apply(snapshot, group.undo(snapshot, field == "previous"))
            }
            "review" | "back" => Ok(draft.clone()),
            _ => group.change(draft, field, value),
        };
        let checked = update.and_then(|next| {
            *draft = next;
            if *draft != before {
                if group.needs_update(&app, &before, draft) {
                    return Err(update_for_pages());
                }
                group.apply(snapshot, &group.changes(&before, draft))?;
            }
            Ok(())
        });
        setup.saved = false;
        setup.warning = checked.err().unwrap_or_default().into();
        setup.review = field == "review" && setup.warning.is_empty() && *draft != before;
        group.show(&mut setup, &before, draft);
        app.set_d5_setup(setup);
    }
}
