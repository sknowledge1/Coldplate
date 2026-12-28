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
        save(device).map_err(|why| -> Box<dyn Error> {
            // i18n: coldplatectl, when a device's save command failed after a change was written; the save may or may not have arrived
            let unconfirmed = tr(
                "The change is active, but its save is not confirmed. Read the device again before another change.",
            );
            format!("{why}\n{unconfirmed}").into()
        })?;
        after(device).map_err(|why| -> Box<dyn Error> {
            // i18n: coldplatectl, when a device no longer holds what was just written, right after its save was sent
            let uncertain = tr(
                "The save was sent, but what the device keeps is uncertain. Read the device again before another change.",
            );
            format!("{why}\n{uncertain}").into()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failed_step_ends_the_save_with_its_own_advice() {
        let steps = ["read", "save", "read"];
        for (fail_at, sent, expected) in [
            (1, 1, "not saved"),
            (2, 2, "not confirmed"),
            (3, 3, "uncertain"),
            (0, 3, ""),
        ] {
            let mut calls = Vec::new();
            let step = |calls: &mut Vec<&str>, step| -> CommandResult {
                calls.push(step);
                if calls.len() == fail_at {
                    return Err("lost reply".into());
                }
                Ok(())
            };
            let result = save_checked(
                Duration::ZERO,
                Ok(()),
                &mut calls,
                |calls| step(calls, "read"),
                |calls| step(calls, "save"),
            );
            assert_eq!(calls, steps[..sent]);
            if fail_at == 0 {
                result.unwrap();
                continue;
            }
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains("lost reply") && error.contains(expected),
                "{error}"
            );
            assert_eq!(error.matches("Read the ").count(), 1, "{error}");
        }
    }
}
