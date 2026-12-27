use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use coldplate_i18n::{tr, trf};
use coldplate_ipc::quadro::{self, AquabusReview, Target};
use coldplate_proto::quadro::{LedController, Settings, Status};

use super::write::{address_warning, list_differences, warn_if_aquaero_present, write_checked};
use super::{RestoreFlags, UNTESTED, open, open_selected, overlap_notes, selected, verify};
use crate::{
    Access, CommandResult, DriverPwm, Keep, STATUS_FILE, STATUS_TIMEOUT, before_write_notice,
    keep_before_write, own_dump, print, refuse_foreign_bytes, save_file, unknown_bytes,
};

pub(super) fn dump(serial: Option<&str>, dir: &Path) -> CommandResult {
    let mut device = open(serial, Access::ReadOnly)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, STATUS_FILE, &status, &mut summary)?;
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
    if let (Ok(status), Ok(report)) = (Status::parse(&status), Settings::from_report(&settings)) {
        let target = Target::from_status(&status);
        if device.still_connected(&status)? {
            save_file(
                dir,
                quadro::BACKUP_NAME,
                &target.backup(&report)?,
                &mut summary,
            )?;
        } else {
            return Err("the QUADRO or its profile changed during the backup".into());
        }
    }
    match device.read_names_report() {
        Ok(names) => save_file(dir, "feature-08.bin", &names, &mut summary)?,
        Err(error) => writeln!(
            summary,
            "{}",
            trf("The names cannot be read: {0}", &[&error])
        )?,
    }
    print(&summary)
}

fn address_line(
    current: &Settings,
    wanted: &mut Settings,
    file_address: bool,
) -> Result<String, String> {
    let (device, file) = (current.aquabus_address(), wanted.aquabus_address());
    if device == file {
        return Ok(String::new());
    }
    if file_address {
        let review = AquabusReview {
            from: device,
            to: file,
        };
        if review.apply(current)? != *wanted {
            return Err(tr(
                "Restore the other settings without --file-address first. Then add --file-address to restore only the address.",
            ));
        }
        return Ok(address_warning(review));
    }
    wanted.keep_aquabus_address(current);
    // i18n: coldplatectl quadro restore, before the list of changes; aquabus is the name of a connection between devices; {0} is the device's address, {1} the file's
    let line = trf(
        "The aquabus address stays {0}. The file holds {1}.",
        &[&device, &file],
    );
    Ok(format!("{line}\n"))
}

fn refuse_out_of_range(wanted: &Settings, current: &Settings) -> CommandResult {
    let refused = wanted.refused_changes(current);
    if refused.is_empty() {
        return Ok(());
    }
    Err(refused
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
        .into())
}

fn check_low_power(current: &Settings, wanted: &Settings, force: bool) -> Result<(), String> {
    let changes = quadro::changes(current, wanted);
    quadro::checked(current, &changes, force)
        .map(drop)
        .map_err(|reason| {
            if force || !quadro::preview(current, &changes).is_ok_and(|review| review.low) {
                return reason;
            }
            // i18n: coldplatectl quadro restore, after the reason why the values are refused. Keep --force unchanged
            let hint = tr("Nothing written. If no pump is on these outputs, add --force.");
            format!("{reason} {hint}")
        })
}

pub(super) fn restore(serial: Option<&str>, file: &Path, flags: RestoreFlags) -> CommandResult {
    let report = quadro::read_file(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if quadro::is_windows_xml(&report) {
        if flags.apply
            || flags.file_address
            || flags.unknown_bytes
            || flags.force
            || !flags.save
            || matches!(flags.keep, Keep::Nothing)
        {
            return Err(
                "Windows XML backups are read-only. Omit all write options to compare settings."
                    .into(),
            );
        }
        let found = selected(serial)?;
        let mut device = open_selected(&found, Access::ReadOnly)?;
        let status = verify(&mut device, &found)?;
        let backup = Target::from_status(&status).windows_backup(&report)?;
        let current = device.read_settings()?;
        if !device.still_connected(&status)? {
            return Err("the QUADRO or its profile changed during the comparison".into());
        }
        let summary = backup.summary(&current)?;
        let details = list_differences(&current.differences(&backup.settings));
        return print(&format!(
            "Read-only comparison: QUADRO -> Windows backup\n{summary}\n{details}"
        ));
    }
    let portable = report.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    if portable && (flags.file_address || flags.unknown_bytes) {
        return Err(
            "a Coldplate backup always keeps the current aquabus address and unknown bytes".into(),
        );
    }
    let found = selected(serial)?;
    let access = if flags.apply {
        Access::ReadWrite
    } else {
        Access::ReadOnly
    };
    let mut device = open_selected(&found, access)?;
    let expected = (flags.apply || portable || serial.is_some())
        .then(|| verify(&mut device, &found))
        .transpose()?;
    let current = device.read_settings()?;
    let mut wanted = if let Some(status) = expected.as_ref().filter(|_| portable) {
        let target = Target::from_status(status);
        let restore = target.restore(&report, &current)?;
        print(&format!(
            "Keeping aquabus address {} and {} differing unknown bytes.\n",
            current.aquabus_address(),
            restore.skipped
        ))?;
        restore.settings
    } else {
        Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()))?
    };

    let mut text = address_line(&current, &mut wanted, flags.file_address)?;
    let differences = current.differences(&wanted);
    let unexplained = current.unexplained_differences(&wanted);
    let address = usize::from(current.aquabus_address() != wanted.aquabus_address());
    if differences.is_empty() && unexplained.is_empty() && address == 0 {
        if text.is_empty() {
            return print("All settings selected for restore already match. Nothing written.\n");
        }
        // i18n: coldplatectl quadro restore, after the line that the device keeps its aquabus address
        let line = tr("Nothing else differs. Nothing written.");
        return print(&format!("{text}{line}\n"));
    }
    text.push_str(&list_differences(&differences));
    text.push_str(&overlap_notes(quadro::changed_overlaps(&current, &wanted)));
    let mut own = true;
    if !unexplained.is_empty() {
        text.push_str(&unknown_bytes(
            &unexplained,
            current.as_report(),
            wanted.as_report(),
            |_| None,
        ));
        own = own_dump(
            file,
            || device.read_status_report(STATUS_TIMEOUT).ok(),
            |report| Status::parse(report).ok().map(|s| s.serial),
        );
        if !own {
            text.push_str(&crate::dump_warning());
        }
    }
    print(&text)?;
    let count = differences.len() + unexplained.len() + address;
    if !flags.apply {
        return crate::preview_restore(count, own, flags.unknown_bytes);
    }
    if !flags.save
        && (differences.iter().any(|d| d.setting.is_lighting())
            || LedController::all().any(|led| current.led(led) != wanted.led(led)))
    {
        print("Without a save the lighting may stay unchanged until the next save.\n")?;
    }
    refuse_out_of_range(&wanted, &current)?;
    if !differences.is_empty() {
        check_low_power(&current, &wanted, flags.force)?;
    }
    refuse_foreign_bytes(own, unexplained.len(), flags.unknown_bytes)?;
    print(UNTESTED)?;
    before_write_notice(device.path(), DriverPwm::Outputs)?;
    warn_if_aquaero_present()?;
    keep_before_write(
        flags.keep,
        "quadro",
        device.path(),
        current.as_report(),
        false,
    )?;
    let status = expected.as_ref().ok_or("missing QUADRO status")?;
    #[expect(
        clippy::disallowed_methods,
        reason = "QUADRO settings from quadro restore --apply, after the backup review and the pump check unless --force; write_checked checks device, profile and settings before the write and around the save"
    )]
    write_checked(&mut device, &found, status, &current, &wanted, flags.save)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::quadro::{Fan, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting};

    use super::*;

    #[test]
    fn only_a_refusal_for_low_power_points_to_force() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 3;
        seal_report(&mut report);
        let mut current = Settings::from_report(&report).unwrap();
        for fan in Fan::all() {
            current.set(Setting::MaximumPower(fan), 10_000).unwrap();
            current.set(Setting::PowerPreset(fan), 5_000).unwrap();
        }
        let fan = Fan::new(0).unwrap();
        let with = |setting, value| {
            let mut wanted = current.clone();
            wanted.set(setting, value).unwrap();
            wanted
        };

        let low = with(Setting::PowerPreset(fan), 500);
        let refused = check_low_power(&current, &low, false).unwrap_err();
        assert!(refused.contains("--force"), "{refused}");
        assert_eq!(check_low_power(&current, &low, true), Ok(()));
        assert_eq!(
            check_low_power(&current, &with(Setting::PowerPreset(fan), 2_000), false),
            Ok(())
        );

        let mut circle = with(Setting::Mode(fan), 4);
        circle.set(Setting::Mode(Fan::new(1).unwrap()), 3).unwrap();
        for force in [false, true] {
            let refused = check_low_power(&current, &circle, force).unwrap_err();
            assert!(!refused.contains("--force"), "{refused}");
        }
    }
}
