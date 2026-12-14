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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_before_save_blocks_it_and_one_after_leaves_it_uncertain() {
        for (fail_at, expected) in [
            (Some(1), Some("not saved")),
            (Some(3), Some("uncertain")),
            (None, None),
        ] {
            let mut calls = Vec::new();
            let result = save_checked(
                Duration::ZERO,
                Ok(()),
                &mut calls,
                |calls| {
                    calls.push("read");
                    if Some(calls.len()) == fail_at {
                        return Err("report changed".into());
                    }
                    Ok(())
                },
                |calls| {
                    calls.push("save");
                    Ok(())
                },
            );
            if fail_at == Some(1) {
                assert_eq!(calls, ["read"]);
            } else {
                assert_eq!(calls, ["read", "save", "read"]);
            }
            if let Some(expected) = expected {
                let error = result.unwrap_err().to_string();
                assert!(error.contains(expected), "{error}");
            } else {
                result.unwrap();
            }
        }
    }
}
