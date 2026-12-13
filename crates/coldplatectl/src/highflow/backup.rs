use std::fmt::Write as _;

use coldplate_ipc::highflow::{self, AlarmReview, Section, backup::Target, names};
use coldplate_proto::highflow::{NameSlot, Names, Settings, alarms_firing_at_once};

use super::{
    Access, CommandResult, DriverPwm, HighFlow, RestoreFlags, SAVE_DELAY, STATUS_TIMEOUT, UNTESTED,
    before_write_notice, keep_before_write, list_differences, open_found, print, save_after,
};

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Page {
    Sensors,
    Display,
    Alarms,
    Rgbpx,
    Names,
}

impl Page {
    fn section(self) -> Section {
        match self {
            Self::Sensors => Section::Calibration,
            Self::Display => Section::Display,
            Self::Alarms => Section::Alarms,
            Self::Rgbpx => Section::Lighting,
            Self::Names => Section::Names,
        }
    }
}

enum Pending {
    Settings(Settings),
    Names(Names),
}

pub(super) fn restore(
    serial: Option<&str>,
    bytes: &[u8],
    page: Option<Page>,
    flags: RestoreFlags,
) -> CommandResult {
    if flags.unknown_bytes {
        return Err(
            "a Coldplate backup always keeps unknown bytes and the meter's system settings".into(),
        );
    }
    if flags.apply && page.is_none() {
        return Err(
            "choose one page to apply with --page sensors, display, alarms, rgbpx or names".into(),
        );
    }
    if flags.apply && matches!(page, Some(Page::Names)) && !flags.save {
        return Err("names must be saved. Remove --no-save".into());
    }
    let found = HighFlow::selected(serial)?;
    let mut device = open_found(
        &found,
        if flags.apply {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    )?;
    let status = device.verified_status(&found, STATUS_TIMEOUT)?;
    let file = Target::from_status(&status).open(bytes)?;
    let settings = device.read_settings()?;
    let labels = device.read_names()?;
    if file.keeps_other_values(&settings, &labels) {
        print("The meter keeps differing system settings, protected names and unknown bytes.\n")?;
    }
    let mut text = String::new();
    let mut pending = None;
    for (group, title) in [
        (Section::Calibration, "sensors"),
        (Section::Display, "display"),
        (Section::Alarms, "alarms"),
        (Section::Lighting, "rgbpx"),
        (Section::Names, "names"),
    ] {
        if page.is_some_and(|p| p.section() != group) {
            continue;
        }
        let edit = if group == Section::Names {
            file.names(&labels).map(|n| n.map(Pending::Names))
        } else {
            file.settings(&settings, group)
                .map(|s| s.map(Pending::Settings))
        };
        let change = match edit {
            Ok(None) => continue,
            Ok(Some(change)) => change,
            Err(message) if !flags.apply && page.is_none() => {
                writeln!(text, "{title} cannot be restored. {message}")?;
                continue;
            }
            Err(message) => return Err(message.into()),
        };
        writeln!(text, "--page {title}")?;
        match &change {
            Pending::Settings(after) => {
                text.push_str(&list_differences(&settings.differences(after)));
                if let Some(review) = highflow::alarm_review(&settings, after) {
                    text.push_str(match review {
                        AlarmReview::SignalDisconnected => "Disconnect the signal cable before applying. A change can cut power immediately.\n",
                        AlarmReview::OutputChecked => "Check that nothing depends on the signal output before applying.\n",
                    });
                    for risk in settings.risks(after) {
                        writeln!(text, "WARNING: {risk}")?;
                    }
                    text.push_str(
                        "Add --force only after checking the alarm actions and wiring.\n",
                    );
                }
            }
            Pending::Names(after) => {
                for edit in names::changes(&labels, after) {
                    let slot = edit.slot.parse::<NameSlot>()?;
                    writeln!(
                        text,
                        "name.{slot}: {:?} -> {:?}",
                        labels.get(slot),
                        edit.name
                    )?;
                }
            }
        }
        pending = Some(change);
    }
    if text.is_empty() {
        return print("All selected settings and names already match. Nothing written.\n");
    }
    print(&text)?;
    if !flags.apply {
        return print(
            "Nothing written. Review one page at a time with --page before adding --apply.\n",
        );
    }
    let Some(change) = pending else { return Ok(()) };
    let changed = "the meter, firmware, settings or names changed. Review the backup again";
    let verify = |device: &mut HighFlow, settings: &Settings, labels: &Names| {
        let current = device.verified_status(&found, STATUS_TIMEOUT)?;
        if current.firmware != status.firmware
            || device.read_settings()? != *settings
            || device.read_names()? != *labels
        {
            return Err(changed.into());
        }
        Ok::<_, Box<dyn std::error::Error>>(current)
    };
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    let (expected, expected_names) = match change {
        Pending::Settings(after) => {
            if highflow::alarm_review(&settings, &after).is_some() && !flags.force {
                return Err("confirm the alarm actions and wiring before applying this page. Nothing written".into());
            }
            keep_before_write(
                flags.keep,
                "highflow",
                device.path(),
                settings.as_report(),
                false,
            )?;
            let live = verify(&mut device, &settings, &labels)?;
            highflow::check_alarms(&settings, &after, &highflow::samples(&live))?;
            if !alarms_firing_at_once(&settings, &after, &live).is_empty() {
                return Err(
                    "this backup could trigger an alarm immediately. Nothing written".into(),
                );
            }
            device.write_settings(&after)?;
            (after, labels)
        }
        Pending::Names(after) => {
            keep_before_write(
                flags.keep,
                "highflow",
                device.path(),
                labels.as_report(),
                true,
            )?;
            verify(&mut device, &settings, &labels)?;
            device.write_names(&after)?;
            (settings, after)
        }
    };
    if !flags.save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || {
        verify(&mut device, &expected, &expected_names)?;
        device.save()?;
        verify(&mut device, &expected, &expected_names)?;
        Ok(())
    })
}
