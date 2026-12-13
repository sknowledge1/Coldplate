use std::fmt::Write as _;

use coldplate_ipc::highflow::{self, Section, backup::Target, names};
use coldplate_proto::highflow::{NameSlot, Names, Settings};

use super::{
    Access, CommandResult, DriverPwm, HighFlow, RestoreFlags, Review, UNTESTED,
    before_write_notice, keep_before_write, list_differences, open_found, print, write,
};

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Page {
    Sensors,
    Display,
    Alarms,
    Standby,
    Rgbpx,
    Names,
}

impl Page {
    fn section(self) -> Section {
        match self {
            Self::Sensors => Section::Calibration,
            Self::Display => Section::Display,
            Self::Alarms => Section::Alarms,
            Self::Standby => Section::Standby,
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
            "a Coldplate backup keeps unknown bytes, USB current settings and the aquabus address"
                .into(),
        );
    }
    if flags.apply && page.is_none() {
        return Err(
            "choose one page to apply with --page sensors, display, alarms, standby, rgbpx or names".into(),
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
    let review = Review::read(&mut device, &found)?;
    let file = Target::from_status(&review.status).open(bytes)?;
    let settings = device.read_settings()?;
    let labels = device.read_names()?;
    if file.keeps_other_values(&settings, &labels) {
        print(
            "The meter keeps its USB current settings, aquabus address, protected names and unknown bytes.\n",
        )?;
    }
    let mut text = String::new();
    let mut pending = None;
    for (group, title) in [
        (Section::Calibration, "sensors"),
        (Section::Display, "display"),
        (Section::Alarms, "alarms"),
        (Section::Standby, "standby"),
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
                if let Some(wiring) = highflow::alarm_review(&settings, after) {
                    if group == Section::Standby {
                        text.push_str(&write::standby_summary(after, &review.status));
                    }
                    text.push_str(write::wiring(wiring));
                    for risk in settings.risks(after) {
                        writeln!(text, "WARNING: {risk}")?;
                    }
                    text.push_str(
                        "Add --force only after checking the alarm actions and wiring.\n",
                    );
                }
                if let Err(message) = highflow::check_status(&settings, after, &review.status) {
                    writeln!(text, "Cannot apply this page. {message}")?;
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
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    let (expected, expected_names) = match change {
        Pending::Settings(after) => {
            highflow::check_status(&settings, &after, &review.status)?;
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
            let live = review.verify(&mut device, &settings, Some(&labels))?;
            highflow::check_status(&settings, &after, &live)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "high flow NEXT settings from one page of a backup"
            )]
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
            review.verify(&mut device, &settings, Some(&labels))?;
            #[expect(
                clippy::disallowed_methods,
                reason = "high flow NEXT names from a backup"
            )]
            device.write_names(&after)?;
            (settings, after)
        }
    };
    review.finish(&mut device, &expected, Some(&expected_names), flags.save)
}
