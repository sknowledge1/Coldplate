use std::error::Error;
use std::time::Duration;

use coldplate_i18n::tr;

use crate::{CommandResult, save_after};

pub(crate) fn save_checked<D>(
    wait: Duration,
    told: CommandResult,
    device: &mut D,
    check: impl Fn(&mut D) -> CommandResult,
    save: impl FnOnce(&mut D) -> CommandResult,
) -> CommandResult {
    save_between(wait, told, device, &check, save, &check)
}

pub(crate) fn save_between<D>(
    wait: Duration,
    told: CommandResult,
    device: &mut D,
    before: impl Fn(&mut D) -> CommandResult,
    save: impl FnOnce(&mut D) -> CommandResult,
    after: impl Fn(&mut D) -> CommandResult,
) -> CommandResult {
    save_after(wait, told, || {
        before(device).map_err(|why| -> Box<dyn Error> {
            // i18n: coldplatectl, when a device no longer holds what was just written, after the wait before its save; nothing was saved
            let unsaved = tr(
                "The change may still be active, but it was not saved. Read the device again before another change.",
            );
            format!("{why}\n{unsaved}").into()
        })?;
        save(device)?;
        after(device).map_err(|why| -> Box<dyn Error> {
            // i18n: coldplatectl, when a device no longer holds what was just written, right after its save was sent
            let uncertain = tr(
                "The save was sent, but what the device keeps is uncertain. Read the device again before another change.",
            );
            format!("{why}\n{uncertain}").into()
        })
    })
}
