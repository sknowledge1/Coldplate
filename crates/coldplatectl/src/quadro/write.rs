use std::error::Error;
use std::fmt::Write as _;
use std::time::Duration;

use coldplate_device::hidraw;
use coldplate_device::quadro::{Error as QuadroError, Quadro, SAVE_DELAY};
use coldplate_i18n::tr;
use coldplate_ipc::quadro::{self, AquabusReview};
use coldplate_proto::quadro::{Difference, Settings, Status};

use super::{selected, shown};
use crate::saving::save_checked;
use crate::{CommandResult, aquabus_address_warning, aquaero_for_quadro_present, print};

pub(super) fn list_differences(differences: &[Difference]) -> String {
    let mut text = String::new();
    for difference in differences {
        let setting = difference.setting;
        let _ = writeln!(
            text,
            "{setting}: {} -> {}",
            shown(setting, difference.from),
            shown(setting, difference.to)
        );
    }
    text
}

pub(super) fn warn_if_aquaero_present() -> CommandResult {
    if !aquaero_for_quadro_present() {
        return Ok(());
    }
    // i18n: coldplatectl quadro restore, before writing; aquabus is the name of a connection between devices
    let text = tr(
        "Warning: an aquaero is connected too. A QUADRO connected to an aquaero by aquabus stores \
         what is written, but does not act on it.",
    );
    print(&format!("{text}\n"))
}

fn unchanged(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    written: &Settings,
) -> CommandResult {
    if selected(Some(&found.serial))? != *found
        || !device.still_connected(status)?
        || device.read_settings()? != *written
    {
        return Err(tr("The QUADRO, its profile or its settings changed.").into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum RestoreChange {
    Settings,
    Address,
    Lighting,
}

impl RestoreChange {
    fn context(self, error: Box<dyn Error>) -> Box<dyn Error> {
        let warning = match self {
            Self::Settings => return error,
            Self::Address => tr("Check cooling before retrying the address change."),
            Self::Lighting => tr("The lighting change is unconfirmed."),
        };
        format!("{error}\n{warning}").into()
    }

    fn failed(self, error: Box<dyn Error>, step: String) -> Box<dyn Error> {
        let detail = self.context(error);
        let advice = tr("Read the QUADRO again before making another change.");
        format!("{detail}\n{step} {advice}").into()
    }
}

fn confirm_restore<D>(
    device: &mut D,
    change: RestoreChange,
    delay: Option<Duration>,
    check: impl Fn(&mut D) -> CommandResult,
    save: impl FnOnce(&mut D) -> Result<(), QuadroError>,
) -> CommandResult {
    let Some(wait) = delay else {
        check(device).map_err(|error| {
            change.failed(error, tr("The final check failed. No save was sent."))
        })?;
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    };
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        wait.as_secs_f32()
    ));
    save_checked(
        wait,
        told,
        device,
        |device| check(device).map_err(|error| change.context(error)),
        |device| {
            save(device).map_err(|error| {
                let message = match &error {
                    QuadroError::Io(io) if hidraw::sent_nothing(io) => {
                        tr("The settings may still be active. No save was sent.")
                    }
                    _ => tr("The save request failed. It may have reached the QUADRO."),
                };
                change.failed(error.into(), message)
            })
        },
    )
}

pub(crate) fn finish_write(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    written: &Settings,
    change: RestoreChange,
    save: bool,
) -> CommandResult {
    confirm_restore(
        device,
        change,
        save.then_some(SAVE_DELAY),
        |device| unchanged(device, found, status, written),
        |device| {
            #[expect(
                clippy::disallowed_methods,
                reason = "the delayed QUADRO save, between two checks of device, profile and the report just written; finish_write is listed, so each caller is marked"
            )]
            device.save()
        },
    )
}

pub(super) fn address_warning(review: AquabusReview) -> String {
    format!(
        "aquabus.address: {} -> {}\n{}{}\n",
        review.from,
        review.to,
        aquabus_address_warning(&review.from, &review.to),
        tr(
            "Check that the address is free on this bus. Changing it can interrupt cooling control by an aquaero. Check the readings and outputs afterwards."
        )
    )
}

pub(crate) fn write_checked(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    before: &Settings,
    after: &Settings,
    save: bool,
) -> CommandResult {
    unchanged(device, found, status, before)
        .map_err(|error| format!("{error}\n{}", tr("Nothing written. Read the device again.")))?;
    let change = if before.aquabus_address() != after.aquabus_address() {
        RestoreChange::Address
    } else if quadro::changes_animation(before, after) {
        RestoreChange::Lighting
    } else {
        RestoreChange::Settings
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the whole QUADRO settings report, after the device, profile and settings check; each caller of write_checked is marked"
    )]
    device.write_settings(after).map_err(|error| {
        change.failed(
            error.into(),
            tr("Coldplate could not confirm the settings write. No save was sent."),
        )
    })?;
    #[expect(
        clippy::disallowed_methods,
        reason = "check the written report before and after the delayed save, or once without saving for --no-save"
    )]
    finish_write(device, found, status, after, change, save).map_err(|error| {
        if error.is::<crate::OutputClosed>() && !matches!(change, RestoreChange::Settings) {
            tr("The QUADRO passed its final check, but standard output was closed.").into()
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_reports_the_failed_step_once_and_never_retries_the_save() {
        for change in [
            RestoreChange::Settings,
            RestoreChange::Lighting,
            RestoreChange::Address,
        ] {
            let checks = ["check", "save", "check"];
            for (save, fail_at, expected, message) in [
                (false, 0, &checks[..1], ""),
                (
                    false,
                    1,
                    &checks[..1],
                    "final check failed. No save was sent",
                ),
                (true, 0, &checks[..], ""),
                (true, 1, &checks[..1], "not saved"),
                (true, 2, &checks[..2], "save request failed"),
                (true, 3, &checks[..], "save was sent"),
            ] {
                let mut calls = Vec::new();
                let step = |calls: &mut Vec<&str>, step: &'static str| -> std::io::Result<()> {
                    calls.push(step);
                    if calls.len() == fail_at {
                        return Err(std::io::Error::other("lost reply"));
                    }
                    Ok(())
                };
                let result = confirm_restore(
                    &mut calls,
                    change,
                    save.then_some(Duration::ZERO),
                    |calls| step(calls, "check").map_err(Into::into),
                    |calls| step(calls, "save").map_err(Into::into),
                );
                assert_eq!(calls, expected);
                if fail_at == 0 {
                    result.unwrap();
                    continue;
                }
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("lost reply") && error.contains(message),
                    "{error}"
                );
                assert_eq!(error.matches("Read the ").count(), 1, "{error}");
                assert_eq!(
                    error.contains("Check cooling"),
                    matches!(change, RestoreChange::Address)
                );
                assert_eq!(
                    error.contains("lighting"),
                    matches!(change, RestoreChange::Lighting)
                );
            }
        }
    }

    #[test]
    fn a_refused_turn_keeps_the_settings_write_separate_from_the_unsent_save() {
        let mut checks = 0;
        let error = confirm_restore(
            &mut checks,
            RestoreChange::Settings,
            Some(Duration::ZERO),
            |checks| {
                *checks += 1;
                Ok(())
            },
            |_| Err(std::io::Error::other(hidraw::Unsent("busy".into())).into()),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(checks, 1);
        assert!(error.contains("busy") && error.contains("No save was sent."));
        assert!(!error.contains("may have reached"));
        assert_eq!(error.matches("Read the ").count(), 1);
    }
}
