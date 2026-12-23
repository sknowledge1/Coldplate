use coldplate_ipc::highflow::alarm_name;
use coldplate_ipc::i18n::{tr, trc, trf};
use coldplate_proto::highflow::{
    Alarm, Kind, NameSlot, Names, Risk, Setting, Settings, SignalOutput,
};
use slint::ModelRc;

use super::super::props::{note_row, picker_row, switch_row, with_help};
use super::Draft;
use crate::{FlowConfirmation, FlowSetup, MeterAlarm, PropRow};

fn signal_name(mode: SignalOutput) -> String {
    match mode {
        SignalOutput::SpeedSignal => tr("Fan speed signal"),
        SignalOutput::FlowSignal => tr("Flow signal"),
        SignalOutput::SpeedFromFlow => tr("Fan speed from flow"),
        SignalOutput::PowerSwitch => tr("Power button"),
        SignalOutput::OnDuringAlarm => tr("On during alarm"),
        SignalOutput::OffDuringAlarm => tr("Off during alarm"),
    }
}

fn signal_note(mode: Option<SignalOutput>) -> String {
    match mode {
        Some(SignalOutput::SpeedSignal | SignalOutput::FlowSignal) => String::new(),
        Some(SignalOutput::SpeedFromFlow) => {
            tr("The meter sends a fan speed signal of 1000 rpm per 100 l/h.")
        }
        Some(SignalOutput::PowerSwitch) => tr(
            "An alarm presses the computer’s power button for one second. This may shut it down or suspend it.",
        ),
        Some(SignalOutput::OnDuringAlarm) => tr(
            "The output switches on during an alarm. Check what the connected equipment will do.",
        ),
        Some(SignalOutput::OffDuringAlarm) => tr(
            "The output switches off during an alarm. A connected power switch can cut power to the computer.",
        ),
        None => {
            tr("Coldplate cannot tell what this signal output does. Alarm changes are unavailable.")
        }
    }
}

fn slot(alarm: Alarm) -> NameSlot {
    match alarm {
        Alarm::Flow => NameSlot::Flow,
        Alarm::Internal => NameSlot::Internal,
        Alarm::External => NameSlot::External,
        Alarm::WaterQuality => NameSlot::WaterQuality,
    }
}

pub(super) fn title(alarm: Alarm, names: Option<&Names>) -> String {
    super::names::named(names, slot(alarm), &alarm_name(alarm))
}

pub(super) fn label(setting: Setting, names: Option<&Names>) -> String {
    match setting {
        Setting::Alarm(a) => trf("{0} alarm", &[&title(a, names)]),
        Setting::AlarmLimit(a) => trf("{0} limit", &[&title(a, names)]),
        Setting::AlarmStartupDelay => tr("Startup delay (s)"),
        Setting::AlarmBuzzer => tr("Sound the buzzer"),
        Setting::AlarmBlinkLed => tr("Flash the internal LED red"),
        Setting::AlarmStopSignal => tr("Stop the speed or flow signal"),
        Setting::SignalOutput => tr("Signal output"),
        _ => setting.to_string(),
    }
}

pub(super) fn value(setting: Setting, raw: i32) -> String {
    match setting {
        Setting::SignalOutput => SignalOutput::from_code(raw)
            .map_or_else(|| trf("Unknown value {0}", &[&raw]), signal_name),
        Setting::AlarmLimit(_) => trf("{0} {1}", &[&setting.format(raw), &setting.unit()]),
        Setting::AlarmStartupDelay => trf("{0} s", &[&raw]),
        _ if raw == 0 => tr("Off"),
        _ => tr("On"),
    }
}

fn field(settings: &Settings, setting: Setting) -> PropRow {
    let raw = settings.get(setting);
    let name = label(setting, None);
    if !setting.accepts(raw) {
        return note_row(&trf("{0}: unknown value {1}", &[&name, &raw]));
    }
    let key = setting.to_string();
    match setting.kind() {
        Kind::Number { .. } => super::field(settings, setting),
        Kind::Switch => switch_row(&key, &name, raw != 0),
        _ => {
            let names = SignalOutput::ALL.map(signal_name);
            let index = SignalOutput::ALL
                .iter()
                .position(|s| s.code() == raw)
                .unwrap_or_default();
            picker_row(&key, &name, &names.each_ref().map(String::as_str), index)
        }
    }
}

pub(super) fn edit(key: &str, input: i32) -> Option<(Setting, i32)> {
    let setting = key.parse::<Setting>().ok()?;
    let raw = if setting == Setting::SignalOutput {
        SignalOutput::ALL.get(input as usize)?.code()
    } else {
        input
    };
    Some((setting, raw))
}

pub(super) fn show(setup: &mut FlowSetup, draft: &Draft) {
    let settings = &draft.after;
    let rows: Vec<_> = Alarm::ALL
        .into_iter()
        .enumerate()
        .map(|(i, alarm)| {
            let sample = draft.alarms.map(|samples| samples[i]);
            let limit = Setting::AlarmLimit(alarm);
            let reading = match sample {
                None => tr("Unavailable"),
                Some(s) => s
                    .value
                    .map_or_else(|| tr("No reading"), |raw| value(limit, raw)),
            };
            MeterAlarm {
                name: draft
                    .saved_names()
                    .and_then(|names| super::names::own(names, slot(alarm)))
                    .unwrap_or_default()
                    .into(),
                enabled: switch_row(
                    &Setting::Alarm(alarm).to_string(),
                    &alarm_name(alarm),
                    settings.get(Setting::Alarm(alarm)) != 0,
                ),
                limit: field(settings, limit),
                trigger: if alarm.fires_below() {
                    trc("alarm", "Below")
                } else {
                    trc("alarm", "Above")
                }
                .into(),
                unit: limit.unit().into(),
                reading: reading.into(),
                reported: sample.is_some_and(|s| s.reported),
            }
        })
        .collect();
    let fields = [
        Setting::AlarmStartupDelay,
        Setting::AlarmBuzzer,
        Setting::AlarmBlinkLed,
        Setting::AlarmStopSignal,
        Setting::SignalOutput,
    ]
    .map(|s| {
        let row = field(settings, s);
        if s == Setting::AlarmStartupDelay {
            with_help(
                row,
                &tr("The meter ignores alarms during the startup delay."),
            )
        } else {
            row
        }
    });
    setup.old_flag = rows.iter().any(|row| row.reported);
    setup.alarms = ModelRc::from(rows.as_slice());
    setup.fields = ModelRc::from(fields.as_slice());
    show_signal(setup, draft);
}

pub(super) fn show_signal(setup: &mut FlowSetup, draft: &Draft) {
    let settings = &draft.after;
    let signal = |s: &Settings| SignalOutput::from_code(s.get(Setting::SignalOutput));
    let from = signal(&draft.before);
    let to = signal(settings);
    setup.signal_known = from.is_some();
    setup.signal_note = signal_note(to).into();
    setup.flow_in_standby = draft
        .before
        .risks(settings)
        .contains(&Risk::FlowAlarmWithComputerOff);
    setup.signal_warning = if from == Some(SignalOutput::OffDuringAlarm) && from != to {
        tr("Leaving this mode could cut power immediately. Disconnect the signal cable first.")
    } else if from.is_some_and(SignalOutput::can_cut_power) || to.is_some_and(SignalOutput::can_cut_power) {
        tr("This output can control power. Disconnect the signal cable before saving and check the wiring and mode before reconnecting it.")
    } else if from != to {
        tr("The signal will change. Disconnect the signal cable before saving and check the receiving device before reconnecting it.")
    } else if setup.confirmation == FlowConfirmation::SignalDisconnected || settings.get(Setting::AlarmStopSignal) != 0 {
        tr("Stopping the signal can make a mainboard report a stopped fan. Disconnect the signal cable before saving.")
    } else {
        String::new()
    }.into();
}
