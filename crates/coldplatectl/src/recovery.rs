use std::env;
use std::path::{Path, PathBuf};

use coldplate_device::octo::Octo;
use coldplate_i18n::trf;
use coldplate_ipc::folders::{self, Folders};
use coldplate_ipc::{Event, Request, ShownNotice, hex};
use coldplate_proto::octo::{Fan, NameSlot, Names};

use crate::octo::OctoGuard;
use crate::through::{service, written_by_service};
use crate::{APP_ID, CommandResult, STATUS_TIMEOUT, print};

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum AlarmChoice {
    SwitchOn,
    LeaveOff,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum StateChoice {
    Retry,
    Reset,
    AcceptAlarms,
}

pub(crate) fn state_recovery(choice: Option<StateChoice>, confirm: bool) -> CommandResult {
    use coldplate_ipc::state::Recovery;
    let mut service = service()?.ok_or("start the Coldplate service to review its state")?;
    let recovery = service.held(|event| match event {
        Event::Hello { protocol, .. } if protocol < coldplate_ipc::STATE_RECOVERY_SINCE => Some(
            Err("update and restart the Coldplate service to review its state"),
        ),
        Event::StateRecovery { recovery } => Some(Ok(recovery)),
        _ => None,
    })??;
    let Some(recovery) = recovery else {
        return print("No service state needs a decision now.\n");
    };
    print(&format!("{}\n", recovery.text()))?;
    if let Some(question) = recovery.question() {
        print(&format!("{question}\n"))?;
    }
    let request = match (&recovery, choice) {
        (Recovery::Alarms { .. }, None) => {
            return print("Use state-recovery accept-alarms --confirm to allow saves.\n");
        }
        (Recovery::Inaccessible, None) => {
            return print("Use state-recovery retry after restoring access.\n");
        }
        (Recovery::Damaged { .. }, None) => {
            return print(
                "Use state-recovery retry after restoring the file, or state-recovery reset --confirm to start fresh.\n",
            );
        }
        (Recovery::Inaccessible | Recovery::Damaged { .. }, Some(StateChoice::Retry)) => {
            Request::ReadState
        }
        (Recovery::Damaged { .. }, Some(StateChoice::Reset))
        | (Recovery::Alarms { .. }, Some(StateChoice::AcceptAlarms)) => {
            if !confirm {
                return print("Nothing changed. Add --confirm to accept.\n");
            }
            Request::ConfirmState { recovery }
        }
        _ => return Err("this choice does not apply. Review coldplatectl state-recovery".into()),
    };
    service.ask(&request)?;
    print(
        "State decision accepted. Run coldplatectl state-recovery to check for any remaining alarm review.\n",
    )
}

pub(crate) fn alarm_recovery(choice: Option<AlarmChoice>, confirm: bool) -> CommandResult {
    let mut service = service()?.ok_or("start the Coldplate service to review the alarm")?;
    let recovery = service.held(|event| match event {
        Event::Hello { protocol, .. } if protocol < coldplate_ipc::ALARM_RECOVERY_SINCE => Some(
            Err("update and restart the Coldplate service to review the alarm"),
        ),
        Event::AlarmRecovery { recovery } => Some(Ok(recovery)),
        _ => None,
    })??;
    let Some(recovery) = recovery else {
        return print("No alarm needs a decision.\n");
    };
    print(&format!("{}\n", recovery.text()))?;
    let Some(choice) = choice else {
        return print(
            "Choose alarm-recovery switch-on or alarm-recovery leave-off to review the effect.\n",
        );
    };
    let switch_on = matches!(choice, AlarmChoice::SwitchOn);
    print(&format!("{}\n", recovery.question(switch_on)))?;
    if !confirm {
        return print("Nothing changed. Add --confirm to accept.\n");
    }
    service.ask(&Request::ResolveAlarm {
        recovery,
        switch_on,
    })?;
    print("Alarm decision accepted.\n")
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum SettingsChoice {
    Keep,
    PutBack,
}

pub(crate) fn settings_recovery(choice: Option<SettingsChoice>, confirm: bool) -> CommandResult {
    let mut service =
        service()?.ok_or("start the Coldplate service to review the OCTO's settings")?;
    let (mut serial, mut names) = (None, None);
    let notice = service.held(|event| match event {
        Event::Hello { protocol, .. } if protocol < coldplate_ipc::CHANGED_NOTICE_SINCE => Some(
            Err("update and restart the Coldplate service to answer the question about the OCTO's settings"),
        ),
        Event::Device { device, .. } => {
            serial = device.map(|device| device.serial);
            names = None;
            None
        }
        Event::Names { report } => {
            names = hex::decode(&report).and_then(|report| Names::from_report(&report).ok());
            None
        }
        Event::DeviceChanged { notice } if serial.is_some() => Some(Ok(notice)),
        _ => None,
    })??;
    let (Some(notice), Some(serial)) = (notice, serial) else {
        return print("No changed OCTO settings need a decision.\n");
    };
    let name = |fan: u8| match (&names, Fan::from_number(usize::from(fan))) {
        (Some(names), Some(fan)) => names.get(NameSlot::Fan(fan)),
        _ => trf("output {0}", &[&fan]),
    };
    print(&format!("OCTO {serial}: {}\n", notice.text(&name)))?;
    let Some(choice) = choice else {
        return print(
            "Choose settings-recovery keep or settings-recovery put-back to review the effect.\n",
        );
    };
    let (profile, last) = (notice.profile, notice.last);
    let shown = Some(ShownNotice { serial, notice });
    let request = match choice {
        SettingsChoice::Keep => {
            print(&format!(
                "Keep leaves the OCTO with the settings it has now. Profile {profile} stays as stored. \
                 A profile load that waited for this answer is dropped.\n"
            ))?;
            Request::KeepDeviceSettings { shown }
        }
        SettingsChoice::PutBack => {
            print(&put_back_text(profile, last))?;
            Request::SwitchProfile {
                profile,
                alarm_now: false,
                put_back: shown,
            }
        }
    };
    if !confirm {
        return print("Nothing changed. Add --confirm to accept.\n");
    }
    service.ask(&request)?;
    match choice {
        SettingsChoice::Keep => print("The OCTO keeps its settings.\n"),
        SettingsChoice::PutBack => written_by_service(),
    }
}

fn put_back_text(profile: u8, last: bool) -> String {
    let check =
        "Check pumps and alarms first: an alarm in them can act on the signal output at once.";
    if last {
        format!(
            "Put back writes the last settings Coldplate confirmed over the OCTO's settings, and \
             the service saves them on the OCTO. Profile {profile} stays as stored and can hold \
             other settings. {check}\n"
        )
    } else {
        format!(
            "Put back writes the settings stored in profile {profile} over the OCTO's settings, and \
             the service saves them on the OCTO. {check}\n"
        )
    }
}

fn check_alarm_file(path: &Path, serial: &str) -> CommandResult {
    let records = coldplate_ipc::state::read(path)
        .and_then(|bytes| {
            bytes
                .map(|bytes| coldplate_ipc::state::Stored::decode(&bytes))
                .transpose()
        })
        .map_err(|error| {
            format!(
                "cannot check {}: {error}. Start the service and run coldplatectl state-recovery",
                path.display()
            )
        })?;
    let Some(records) = records else {
        return Ok(());
    };
    if records.check_alarms {
        return Err(
            "review the OCTO alarms first. Start the service and run coldplatectl state-recovery"
                .into(),
        );
    }
    if records.alarms_off.contains_key(serial) {
        return Err("an OCTO alarm may still be off. Start the Coldplate service and run coldplatectl alarm-recovery".into());
    }
    Ok(())
}

pub(crate) fn check_direct_alarm(device: &mut Octo, guard: &mut OctoGuard) -> CommandResult {
    guard.read(device, STATUS_TIMEOUT)?;
    let serial = guard.target.serial();
    let named = folders::named().map(|root| Folders::under(&root));
    let own = Folders::own();
    let shared = Folders::shared();
    if named.is_none() && own.is_none() && shared.is_none() {
        return Err("cannot find the service state to check for a pending alarm".into());
    }
    if let (None, Some(own), Some(shared)) = (&named, &own, &shared)
        && shared.missing(own)
    {
        return Err(
            "the Coldplate folder is missing. Restore access before writing settings or names"
                .into(),
        );
    }
    let flatpak = env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".var/app")
            .join(APP_ID)
            .join("data/coldplate/state.json")
    });
    for path in [named, own, shared]
        .into_iter()
        .flatten()
        .map(|folders| folders.state)
        .chain(flatpak)
    {
        check_alarm_file(&path, serial)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn put_back_says_which_settings_it_writes() {
        let last = super::put_back_text(2, true);
        assert!(last.contains("the last settings Coldplate confirmed"));
        assert!(last.contains("Profile 2 stays as stored"));
        let stored = super::put_back_text(2, false);
        assert!(stored.contains("the settings stored in profile 2"));
    }

    #[test]
    fn a_pending_alarm_blocks_direct_saves_only_for_its_octo() {
        let folder = env::temp_dir().join(format!("coldplate-alarm-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("state.json");
        assert!(check_alarm_file(&file, "12345-00042").is_ok());
        fs::write(
            &file,
            r#"{"alarms_off":{"12345-00042":{"alarms":128,"checksum":10}}}"#,
        )
        .unwrap();
        assert!(check_alarm_file(&file, "12345-00042").is_err());
        assert!(check_alarm_file(&file, "12345-00043").is_ok());
        for data in ["{", r#"{"check_alarms":true}"#, r#"{"shutdowns":"lost"}"#] {
            fs::write(&file, data).unwrap();
            assert!(check_alarm_file(&file, "12345-00043").is_err());
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
