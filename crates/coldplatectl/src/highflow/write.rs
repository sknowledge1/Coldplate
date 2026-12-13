use std::error::Error;
use std::fmt::Write as _;

use coldplate_device::hidraw::Found;
use coldplate_ipc::highflow::{self, AlarmReview, Section};
use coldplate_proto::highflow::{Alarm, Names, Setting, Settings, Status, alarms_firing_at_once};

use super::{
    CommandResult, DriverPwm, HighFlow, Keep, SAVE_DELAY, STATUS_TIMEOUT, UNTESTED,
    before_write_notice, check_risks, finish_write, keep_before_write, print, save_after, shown,
    wrapped,
};

pub(super) fn wiring(review: AlarmReview) -> &'static str {
    match review {
        AlarmReview::SignalDisconnected => {
            "Disconnect the signal cable before applying. A change can cut power immediately.\n"
        }
        AlarmReview::OutputChecked => {
            "Check that nothing depends on the signal output before applying.\n"
        }
    }
}

pub(super) fn standby_summary(after: &Settings, status: &Status) -> String {
    let mut text = String::from("Standby and alarm actions after this change:\n");
    for setting in Setting::all() {
        if highflow::section(setting) == Some(Section::Standby) {
            let _ = writeln!(text, "  {setting} = {}", shown(setting, after.get(setting)));
        }
    }
    for setting in [
        Setting::AlarmStartupDelay,
        Setting::AlarmBuzzer,
        Setting::AlarmBlinkLed,
        Setting::AlarmStopSignal,
        Setting::SignalOutput,
    ] {
        let raw = after.get(setting);
        let value = if setting.accepts(raw) {
            shown(setting, raw)
        } else {
            format!("unknown value {raw}")
        };
        let _ = writeln!(text, "  {setting} = {value}");
    }
    for (alarm, sample) in Alarm::ALL.into_iter().zip(highflow::samples(status)) {
        let switch = Setting::Alarm(alarm);
        if after.get(switch) == 0 {
            let _ = writeln!(text, "  {switch} = off");
            continue;
        }
        let limit = Setting::AlarmLimit(alarm);
        let condition = if alarm.fires_below() {
            "below"
        } else {
            "above"
        };
        let reading = sample
            .value
            .map_or_else(|| "missing".to_string(), |v| shown(limit, v));
        let _ = writeln!(
            text,
            "  {switch} = on, {condition} {}, last reading {reading}",
            shown(limit, after.get(limit))
        );
        if let Some(other) = sample.second_flow {
            let _ = writeln!(text, "  Second flow reading: {}", shown(limit, other));
        } else if sample.second_flow_missing {
            text.push_str("  Second flow reading: missing\n");
        }
    }
    text
}

pub(super) fn standby_review(
    before: &Settings,
    after: &Settings,
    status: &Status,
    force: bool,
) -> CommandResult {
    highflow::check_limits(before, after)?;
    print(&standby_summary(after, status))?;
    if let Some(review) = highflow::alarm_review(before, after) {
        print(wiring(review))?;
    }
    for risk in before.risks(after) {
        print(&wrapped(&format!("WARNING: {risk}")))?;
    }
    if after.get(Setting::Alarm(Alarm::Flow)) != 0
        && before.differences(after).iter().any(|d| {
            matches!(
                d.setting,
                Setting::Coolant
                    | Setting::Connector
                    | Setting::CalibrationRate(_)
                    | Setting::CalibrationCorrection(_)
            )
        })
    {
        print(
            "WARNING: changing flow calibration at the same time can affect the alarm. Coldplate cannot predict the new flow.\n",
        )?;
    }
    print_readings(before, after, status)?;
    if !force {
        print("Add --force only after checking the alarm actions and signal wiring.\n")?;
    }
    Ok(())
}

fn print_readings(before: &Settings, after: &Settings, status: &Status) -> CommandResult {
    for risk in alarms_firing_at_once(before, after, status) {
        print(&wrapped(&format!("WARNING: {risk}")))?;
    }
    Ok(())
}

pub(super) struct Review<'a> {
    found: &'a Found,
    pub status: Status,
}

impl<'a> Review<'a> {
    pub fn read(device: &mut HighFlow, found: &'a Found) -> Result<Self, String> {
        Ok(Self {
            found,
            status: device.verified_status(found, STATUS_TIMEOUT)?,
        })
    }

    pub fn verify(
        &self,
        device: &mut HighFlow,
        settings: &Settings,
        names: Option<&Names>,
    ) -> Result<Status, Box<dyn Error>> {
        let current =
            device.fresh_verified_status(self.found, self.status.firmware, STATUS_TIMEOUT)?;
        if device.read_settings()? != *settings {
            return Err("the meter settings changed. Read the meter again".into());
        }
        if let Some(labels) = names
            && device.read_names()? != *labels
        {
            return Err("the meter names changed. Read the meter again".into());
        }
        Ok(current)
    }

    pub fn write(
        &self,
        device: &mut HighFlow,
        before: &Settings,
        after: &Settings,
        keep: Keep,
        force: bool,
        save: bool,
    ) -> CommandResult {
        let verify = before.differences(after).iter().any(|d| {
            matches!(
                highflow::section(d.setting),
                Some(Section::Standby | Section::Aquabus | Section::UsbCurrent)
            )
        });
        let sensitive = before.standby_affects_alarms(after);
        if sensitive {
            standby_review(before, after, &self.status, force)?;
            if !force {
                return Err(
                    "confirm the alarm actions and wiring before changing standby. Nothing written"
                        .into(),
                );
            }
        } else {
            check_risks(device, before, after, force)?;
        }
        print(UNTESTED)?;
        before_write_notice(device.path(), DriverPwm::Apart)?;
        keep_before_write(keep, "highflow", device.path(), before.as_report(), false)?;
        if verify {
            let live = self.verify(device, before, None)?;
            if sensitive
                && alarms_firing_at_once(before, after, &live)
                    != alarms_firing_at_once(before, after, &self.status)
            {
                print_readings(before, after, &live)?;
            }
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "high flow NEXT settings after their review"
        )]
        device.write_settings(after)?;
        if verify {
            self.finish(device, after, None, save)
        } else {
            finish_write(device, save)
        }
    }

    pub fn finish(
        &self,
        device: &mut HighFlow,
        expected: &Settings,
        names: Option<&Names>,
        save: bool,
    ) -> CommandResult {
        if !save {
            return print("Written and read back. Not saved: a power loss will undo this.\n");
        }
        let told = print(&format!(
            "Written and read back. Saving in {:.1} s.\n",
            SAVE_DELAY.as_secs_f32()
        ));
        save_after(SAVE_DELAY, told, || {
            self.verify(device, expected, names)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "the high flow NEXT save, between two checks of the meter and what was written"
            )]
            device.save()?;
            self.verify(device, expected, names)?;
            Ok(())
        })
    }
}
