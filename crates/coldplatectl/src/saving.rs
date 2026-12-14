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

    const WRITTEN: [u8; 4] = [0x03, 0x01, 0x02, 0x03];

    struct StandIn {
        stored: Vec<u8>,
        reads: usize,
        saved: usize,
        unreadable: bool,
        changed_after_save: bool,
    }

    impl StandIn {
        fn holding(stored: &[u8]) -> Self {
            Self {
                stored: stored.to_vec(),
                reads: 0,
                saved: 0,
                unreadable: false,
                changed_after_save: false,
            }
        }

        fn run(&mut self) -> CommandResult {
            save_checked(
                Duration::ZERO,
                Ok(()),
                self,
                |device| {
                    device.reads += 1;
                    if device.unreadable {
                        return Err("no reply".into());
                    }
                    if device.stored != WRITTEN {
                        return Err("the report changed".into());
                    }
                    Ok(())
                },
                |device| {
                    device.saved += 1;
                    if device.changed_after_save {
                        device.stored[1] ^= 0xff;
                    }
                    Ok(())
                },
            )
        }
    }

    #[test]
    fn an_unchanged_report_is_saved_once_between_two_reads() {
        let mut device = StandIn::holding(&WRITTEN);
        device.run().unwrap();
        assert_eq!((device.reads, device.saved), (2, 1));
    }

    #[test]
    fn a_report_changed_during_the_wait_is_not_saved() {
        let mut changed = WRITTEN;
        changed[2] = 0x7f;
        let mut device = StandIn::holding(&changed);
        let error = device.run().unwrap_err().to_string();
        assert_eq!((device.reads, device.saved), (1, 0));
        assert!(error.contains("the report changed"), "{error}");
        assert!(error.contains("it was not saved"), "{error}");
        assert!(error.contains("Read the device again"), "{error}");
        assert_eq!(device.stored, changed);
    }

    #[test]
    fn a_failed_read_before_the_save_sends_no_save() {
        let mut device = StandIn::holding(&WRITTEN);
        device.unreadable = true;
        let error = device.run().unwrap_err().to_string();
        assert_eq!((device.reads, device.saved), (1, 0));
        assert!(error.contains("no reply"), "{error}");
        assert!(error.contains("it was not saved"), "{error}");
    }

    #[test]
    fn a_report_changed_by_the_save_leaves_the_saved_state_uncertain() {
        let mut device = StandIn::holding(&WRITTEN);
        device.changed_after_save = true;
        let error = device.run().unwrap_err().to_string();
        assert_eq!((device.reads, device.saved), (2, 1));
        assert!(error.contains("uncertain"), "{error}");
        assert!(!error.contains("not saved"), "{error}");
    }
}
