use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use coldplate_engine::aquaero4::names::{self, Answer, Failure, Fresh, Port, Quiet};
use coldplate_ipc::i18n::tr;
use coldplate_ipc::{Aquaero4Change, Event, Request};
use coldplate_proto::aquaero4::{
    Command, Output, SETTINGS_LEN, STATUS_REPORT_LEN, Status, StatusReport,
};

use super::Device;

const PROFILE: usize = 0x082;
const SCREEN: usize = 0x176;
const ALARM_NOW: usize = 0x1D9;
const PROFILE_SWITCH: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trial {
    None,
    PowerCut,
    SaveLost,
    SaveUnsure,
    MenuOpened,
    ProfileSwitched,
    LoadProfile,
    UnknownProfile,
    Alarm,
    Wait,
}

impl Trial {
    fn chosen() -> Self {
        match std::env::var("COLDPLATE_DEMO_AQUAERO4").as_deref() {
            Ok("power-cut") => Self::PowerCut,
            Ok("save-lost") => Self::SaveLost,
            Ok("save-unsure") => Self::SaveUnsure,
            Ok("menu") => Self::MenuOpened,
            Ok("profile") => Self::ProfileSwitched,
            Ok("load-profile") => Self::LoadProfile,
            Ok("unknown-profile") => Self::UnknownProfile,
            Ok("alarm") => Self::Alarm,
            Ok("wait") => Self::Wait,
            _ => Self::None,
        }
    }
}

pub(super) struct Unit {
    working: [u8; STATUS_REPORT_LEN],
    stored: [u8; SETTINGS_LEN],
    trial: Trial,
    folder: PathBuf,
    read: Option<(u32, Answer)>,
    quiet: Quiet,
    profile_switch: Option<Instant>,
}

impl Unit {
    pub fn new(mut report: [u8; STATUS_REPORT_LEN], folder: PathBuf) -> Self {
        let trial = Trial::chosen();
        if trial == Trial::Alarm {
            report[ALARM_NOW] = 1 << 4;
        }
        let mut unit = Self {
            working: report,
            stored: std::array::from_fn(|n| report[n]),
            trial,
            folder,
            read: None,
            quiet: Quiet::known(),
            profile_switch: matches!(trial, Trial::LoadProfile | Trial::UnknownProfile)
                .then(|| Instant::now() + PROFILE_SWITCH),
        };
        unit.wait_after_start();
        unit
    }

    fn wait_after_start(&mut self) {
        if self.trial == Trial::Wait
            && let Ok(report) = StatusReport::parse(&self.working)
        {
            self.quiet = Quiet::first(&report, Instant::now());
        }
    }

    fn switches_profile(&mut self) -> bool {
        let due = self
            .profile_switch
            .take_if(|due| Instant::now() >= *due)
            .is_some();
        if due {
            match self.trial {
                Trial::LoadProfile => {
                    self.working[PROFILE] = 1;
                    self.working[0x0DE..0x0E0].copy_from_slice(&320u16.to_be_bytes());
                }
                Trial::UnknownProfile => self.working[PROFILE] = 255,
                _ => self.working[PROFILE] ^= 1,
            }
        }
        due
    }

    pub fn status(&self) -> Status {
        Status::parse(&self.working).expect("the made-up report stays valid")
    }

    pub fn service_restarted(&mut self) {
        self.read = None;
        self.wait_after_start();
        if matches!(self.trial, Trial::PowerCut | Trial::SaveLost) {
            self.working[..SETTINGS_LEN].copy_from_slice(&self.stored);
        }
        if self.trial == Trial::MenuOpened {
            self.working[SCREEN] = 1;
        }
    }

    fn answer(&mut self, request: &Request) -> Result<Answer, Failure> {
        let folder = self.folder.clone();
        match request {
            Request::SetAquaero4Names { serial, edit, .. } => {
                let review = self
                    .read
                    .take()
                    .filter(|(query, _)| *query == edit.read)
                    .map(|(_, answer)| answer)
                    .ok_or_else(|| Failure::unread(tr("Read the aquaero 4 names again.")))?;
                if edit.change == Aquaero4Change::Save && self.trial == Trial::MenuOpened {
                    self.working[SCREEN] = 1;
                    self.trial = Trial::None;
                }
                let quiet = self.quiet;
                names::change(self, serial, &review, &edit.change, &folder, quiet, &|_| {
                    Ok(())
                })
            }
            Request::ReadAquaero4Names { serial, .. } => names::read(self, serial, &folder),
            _ => Err(Failure::unread(tr("Read the aquaero 4 names again."))),
        }
    }
}

impl Port for Unit {
    fn next(&mut self) -> Result<Fresh, String> {
        Ok(Fresh {
            report: StatusReport::parse(&self.working).map_err(|e| e.to_string())?,
            received: Instant::now(),
        })
    }

    fn send(
        &mut self,
        output: &Output,
        check: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        check()?;
        let settings = output.settings();
        match output.command().map_err(io::Error::other)? {
            Command::Use => {
                self.working[..SETTINGS_LEN].copy_from_slice(settings.as_bytes());
                if self.trial == Trial::MenuOpened {
                    self.working[SCREEN] = 0;
                }
            }
            Command::Save if self.trial == Trial::SaveLost => {}
            Command::Save => {
                self.stored = *settings.as_bytes();
                match self.trial {
                    Trial::SaveUnsure => return Err(io::ErrorKind::TimedOut.into()),
                    Trial::ProfileSwitched => {
                        self.profile_switch = Some(Instant::now() + PROFILE_SWITCH);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

impl Device {
    pub(super) fn follow_aquaero4_profile(&mut self) -> Vec<Event> {
        if !self.aquaero4.switches_profile() {
            return Vec::new();
        }
        let mut events = self.refresh_hardware(false);
        events.extend(self.session.set_seen(self.seen()));
        events
    }

    pub(super) fn answer_aquaero4(&mut self, request: &Request) -> Option<Vec<Event>> {
        let (Request::ReadAquaero4Names { serial, query }
        | Request::SetAquaero4Names { serial, query, .. }) = request
        else {
            return None;
        };
        if !self.session.monitor().boards
            || self.aquaero4.status().serial_text().as_ref() != Some(serial)
        {
            let message = tr("No aquaero 4 is available.");
            return Some(vec![Event::Failed { message }]);
        }
        let mut events = vec![Event::Done];
        events.push(match self.aquaero4.answer(request) {
            Ok(answer) => {
                self.aquaero4.read = Some((*query, answer.clone()));
                answer.event(serial.clone(), *query)
            }
            Err(failure) => failure.event(serial.clone(), *query),
        });
        if matches!(request, Request::SetAquaero4Names { .. }) {
            events.extend(self.refresh_hardware(false));
            events.extend(self.session.set_seen(self.seen()));
        }
        Some(events)
    }
}
