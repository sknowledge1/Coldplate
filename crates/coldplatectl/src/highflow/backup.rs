use std::error::Error;
use std::fmt::Write as _;

use coldplate_i18n::tr;
use coldplate_ipc::highflow::backup::{Backup, Target};
use coldplate_ipc::highflow::{self, AlarmSample, Section, names};
use coldplate_proto::highflow::{NameSlot, Names, Settings, Status, alarms_firing_at_once};

use super::shared::{Meter, Wanted};
use super::{
    Access, CommandResult, DriverPwm, HighFlow, Keep, RestoreFlags, Review, UNTESTED,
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
    if flags.apply
        && flags.save
        && flags.keep == Keep::Copy
        && let Some(meter) = Meter::reviewed(&found)?
    {
        let file = meter.target().open(bytes)?;
        let review = &meter.review;
        if let Some(change) = preview(
            &file,
            &review.settings,
            &review.names,
            &review.alarms,
            page,
            flags,
            |after| highflow::check_alarms(&review.settings, after, &review.alarms),
        )? {
            if let Wanted::Settings { after, .. } = &change
                && !alarms_firing_at_once(&review.settings, after, &Status::default()).is_empty()
            {
                // i18n: the high flow NEXT service checks alarm risks before restoring this page
                let note = tr(
                    "The service will check for alarms again with fresh readings before writing.",
                );
                print(&format!("{note}\n"))?;
            }
            return meter.write(change);
        }
        return Ok(());
    }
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
    let samples = highflow::samples(&review.status);
    let check = |after: &Settings| highflow::check_status(&settings, after, &review.status);
    let Some(change) = preview(&file, &settings, &labels, &samples, page, flags, check)? else {
        return Ok(());
    };
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    let (expected, expected_names) = match change {
        Wanted::Settings { after, .. } => {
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
        Wanted::Names(after) => {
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

fn preview(
    file: &Backup,
    settings: &Settings,
    labels: &Names,
    samples: &[AlarmSample; 4],
    page: Option<Page>,
    flags: RestoreFlags,
    check: impl Fn(&Settings) -> Result<(), String>,
) -> Result<Option<Wanted>, Box<dyn Error>> {
    if file.keeps_other_values(settings, labels) {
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
            file.names(labels).map(|n| n.map(Wanted::Names))
        } else {
            file.settings(settings, group).map(|s| {
                s.map(|after| Wanted::Settings {
                    alarm_review: highflow::alarm_review(settings, &after),
                    after,
                })
            })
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
            Wanted::Settings {
                after,
                alarm_review,
            } => {
                text.push_str(&list_differences(&settings.differences(after)));
                if let Some(wiring) = *alarm_review {
                    if group == Section::Standby {
                        text.push_str(&write::standby_summary(after, samples));
                    }
                    text.push_str(write::wiring(wiring));
                    for risk in settings.risks(after) {
                        writeln!(text, "WARNING: {risk}")?;
                    }
                    text.push_str(
                        "Add --force only after checking the alarm actions and wiring.\n",
                    );
                }
                if let Err(message) = check(after) {
                    if flags.apply {
                        print(&text)?;
                        return Err(message.into());
                    }
                    writeln!(text, "Cannot apply this page. {message}")?;
                }
                if flags.apply && alarm_review.is_some() && !flags.force {
                    print(&text)?;
                    return Err("confirm the alarm actions and wiring before applying this page. Nothing written".into());
                }
            }
            Wanted::Names(after) => {
                for edit in names::changes(labels, after) {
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
        print("All selected settings and names already match. Nothing written.\n")?;
        return Ok(None);
    }
    print(&text)?;
    if !flags.apply {
        print("Nothing written. Review one page at a time with --page before adding --apply.\n")?;
        return Ok(None);
    }
    Ok(pending)
}
