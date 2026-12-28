use std::error::Error;
use std::fmt::Write as _;

use coldplate_i18n::tr;
use coldplate_ipc::highflow::backup::{Backup, Target};
use coldplate_ipc::highflow::{self, AlarmSample, Section, names};
use coldplate_proto::highflow::{NameSlot, Names, Settings, Status, alarms_firing_at_once};

use super::shared::{Meter, Wanted};
use super::{
    Access, CommandResult, HighFlow, RestoreFlags, Review, list_differences, open_found, print,
    write,
};
use crate::through;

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
    let found = HighFlow::selected(serial)?;
    if flags.apply {
        let meter = Meter::reviewed(&found, through::for_pages(flags.save, flags.keep)?)?;
        let file = meter.target().open(bytes)?;
        let review = &meter.review;
        let Some(change) = preview(
            &file,
            &review.settings,
            &review.names,
            &review.alarms,
            page,
            flags,
            |after| highflow::check_alarms(&review.settings, after, &review.alarms),
        )?
        else {
            return Ok(());
        };
        if let Wanted::Settings { after, .. } = &change
            && !alarms_firing_at_once(&review.settings, after, &Status::default()).is_empty()
        {
            let note =
                // i18n: the high flow NEXT service checks alarm risks before restoring this page
                tr("The service will check for alarms again with fresh readings before writing.");
            print(&format!("{note}\n"))?;
        }
        return meter.write(change);
    }
    let mut device = open_found(&found, Access::ReadOnly)?;
    let review = Review::read(&mut device, &found)?;
    let file = Target::from_status(&review.status).open(bytes)?;
    let settings = device.read_settings()?;
    let labels = device.read_names()?;
    let samples = highflow::samples(&review.status);
    let check = |after: &Settings| highflow::check_status(&settings, after, &review.status);
    preview(&file, &settings, &labels, &samples, page, flags, check).map(drop)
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
