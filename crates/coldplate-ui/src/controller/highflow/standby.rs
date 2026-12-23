use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::highflow::{Alarm, Setting};
use slint::ModelRc;

use super::super::props::switch_row;
use super::{Draft, alarms};
use crate::{FlowConfirmation, FlowSetup};

const FLAGS: [Setting; 7] = [
    Setting::StandbyWhenUsbDisconnected,
    Setting::StandbyOnUsbSuspend,
    Setting::StandbyWithoutAquabus,
    Setting::StandbyAlarmsOff,
    Setting::StandbyDisplayOff,
    Setting::StandbyLedsOff,
    Setting::StandbyVolumeStops,
];

pub(super) fn label(setting: Setting) -> String {
    match setting {
        Setting::StandbyWhenUsbDisconnected => tr("Allow standby when USB is disconnected"),
        Setting::StandbyOnUsbSuspend => tr("Allow standby on USB suspend"),
        Setting::StandbyWithoutAquabus => tr("Allow standby without aquabus"),
        Setting::StandbyAlarmsOff => tr("Pause alarm monitoring"),
        Setting::StandbyDisplayOff => tr("Turn off the display"),
        Setting::StandbyLedsOff => tr("Turn off the LEDs"),
        Setting::StandbyVolumeStops => tr("Pause volume counting"),
        _ => setting.to_string(),
    }
}

fn alarm_summary(draft: &Draft) -> String {
    let settings = &draft.after;
    let mut lines = Vec::new();
    for (index, alarm) in Alarm::ALL.into_iter().enumerate() {
        let sample = draft.alarms.map(|readings| readings[index]);
        if settings.get(Setting::Alarm(alarm)) != 0 {
            let limit = Setting::AlarmLimit(alarm);
            let threshold = alarms::value(limit, settings.get(limit));
            let reading = sample
                .and_then(|s| s.value)
                .map_or_else(|| tr("No reading"), |raw| alarms::value(limit, raw));
            let name = alarms::title(alarm, draft.saved_names());
            let values: [&dyn std::fmt::Display; 3] = [&name, &threshold, &reading];
            lines.push(if alarm.fires_below() {
                trf("{0}: below {1}, last reading {2}", &values)
            } else {
                trf("{0}: above {1}, last reading {2}", &values)
            });
            if let Some(other) = sample.and_then(|s| s.second_flow) {
                lines.push(trf(
                    "Flow after corrections: {0}",
                    &[&alarms::value(limit, other)],
                ));
            }
        }
        if sample.is_some_and(|s| s.reported) {
            lines.push(trf(
                "{0} alarm reported. This flag may refer to an earlier alarm.",
                &[&alarms::title(alarm, draft.saved_names())],
            ));
        }
    }
    if Alarm::ALL
        .into_iter()
        .all(|alarm| settings.get(Setting::Alarm(alarm)) == 0)
    {
        lines.insert(0, tr("No alarms are enabled."));
    }
    let delay = settings.get(Setting::AlarmStartupDelay);
    lines.push(if Setting::AlarmStartupDelay.accepts(delay) {
        trf("Startup delay: {0} s", &[&delay])
    } else {
        trf("Startup delay: unknown value {0}", &[&delay])
    });
    for setting in [
        Setting::AlarmBuzzer,
        Setting::AlarmBlinkLed,
        Setting::AlarmStopSignal,
        Setting::SignalOutput,
    ] {
        lines.push(trf(
            "{0}: {1}",
            &[
                &alarms::label(setting, None),
                &alarms::value(setting, settings.get(setting)),
            ],
        ));
    }
    lines.join("\n")
}

pub(super) fn show(setup: &mut FlowSetup, draft: &Draft) {
    let on = |setting| draft.after.get(setting) != 0;
    let flags = FLAGS.map(|s| switch_row(&s.to_string(), &label(s), on(s)));
    setup.fields = ModelRc::from(flags.as_slice());
    let mut notes = Vec::new();
    if flags[..3].iter().any(|flag| flag.on) {
        if on(Setting::StandbyWithoutAquabus) {
            notes.push(tr("Without an aquabus connection the meter may stay in standby. Coldplate cannot detect this connection."));
        }
        if on(Setting::StandbyAlarmsOff) {
            notes.push(tr(
                "In standby the meter stops checking alarms, even if the computer is running.",
            ));
        }
    } else {
        notes.push(tr("No known standby trigger is selected."));
    }
    setup.standby_warning = notes.join("\n").into();
    if setup.confirmation != FlowConfirmation::None {
        alarms::show_signal(setup, draft);
        setup.standby_alarms = alarm_summary(draft).into();
    }
}
