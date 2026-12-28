mod change;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use coldplate_device::aquastream_xt::{AquastreamXt, Failure, unconfirmed};
use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_ipc::aquastream_xt::{Edit, folder};
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{Event, HostSensorInfo, Unit, hex};
use coldplate_proto::aquastream_xt::{Settings, Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::{Family, SpeedInput, serial_id};
use crate::reviews::{Devices, Operation};
use crate::usb_readings::{self, Report, STALE};

impl Report for Status {
    type Feeder = ();
    type Input = Worker<Self>;
    const NAME: &'static str = Self::LABEL;
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        AquastreamXt::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 11] {
    let whole = |v: u32| i64::from(v) * 100;
    let centivolts = |mv: u32| Some((i64::from(mv) + 5) / 10);
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "controller",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            s.controller_centidegrees.map(i64::from),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            s.pump_rpm.map(whole),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centivolts(s.pump_millivolts),
        ),
        (
            "pump/current",
            tr_later("Estimated pump current"),
            Unit::Milliampere,
            s.pump_milliamps.map(whole),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            s.fan_rpm.map(whole),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centivolts(s.fan_millivolts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(whole(u32::from(s.firmware))),
        ),
        (
            "pump/max-speed",
            tr_later("Maximum pump speed"),
            Unit::Rpm,
            s.pump_max_rpm.map(whole),
        ),
        (
            "fan/output",
            tr_later("Fan output"),
            Unit::Percent,
            Some(i64::from(s.fan_output_hundredths)),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::AQUASTREAM_XT.source(serial);
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let reader = self.readers.get_mut(serial);
            let fresh = reader.as_ref().is_some_and(|r| r.fresh);
            let status = reader.and_then(|r| {
                r.fresh = false;
                r.current()
            });
            host.extend(values(status));
            let id = serial_id(serial);
            for (channel, rpm) in [
                ("pump", status.and_then(|s| s.pump_rpm)),
                ("fan", status.and_then(|s| s.fan_rpm)),
            ] {
                speeds.push(SpeedInput::new(
                    format!("host/aquastreamxt/{id}/{channel}/speed"),
                    rpm.filter(|_| fresh),
                ));
            }
        }
    }
}

struct SettingsRead {
    answer: Receiver<change::Answer>,
    since: Instant,
}

const WRITE_WAIT: Duration = Duration::from_secs(30);

fn failed(writing: bool) -> Failure {
    if writing {
        Failure::Unconfirmed(unconfirmed())
    } else {
        Failure::Refused(tr(
            "The aquastream XT connection changed during the read. Read again.",
        ))
    }
}

impl SettingsRead {
    fn poll(&mut self, now: Instant, writing: bool) -> Option<change::Answer> {
        let waited = now.saturating_duration_since(self.since);
        Some(match self.answer.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Disconnected) => Err(failed(writing)),
            Err(TryRecvError::Empty) if writing && waited > WRITE_WAIT => Err(failed(true)),
            Err(TryRecvError::Empty) if !writing && waited > STALE => Err(Failure::Refused(tr(
                "The aquastream XT did not answer. Read again.",
            ))),
            Err(TryRecvError::Empty) => return None,
        })
    }
}

struct Review {
    settings: Settings,
    undo: Option<u8>,
    original: Option<u8>,
}

impl Review {
    fn after(&self, edit: Edit, dir: &Path) -> Result<Settings, String> {
        let after = edit.after(&self.settings, dir)?;
        let offered = match edit {
            Edit::FanPower { .. } => return Ok(after),
            Edit::Undo { .. } => self.undo,
            Edit::Original { .. } => self.original,
        };
        if offered != Some(after.fan_power_byte()) {
            return Err(stale_review());
        }
        Ok(after)
    }
}

#[derive(Default)]
pub(crate) struct SettingsReads {
    reads: Devices<Review, SettingsRead>,
}

fn stale_review() -> String {
    tr(
        "The aquastream XT changed or reconnected after the review. Read it again and review the change.",
    )
}

impl SettingsReads {
    pub fn look(&mut self, nodes: &[Found]) {
        self.reads.look::<Status>(nodes);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the request's fields plus the service state a read or write needs"
    )]
    pub fn start(
        &mut self,
        watch: &mut Watch,
        client: u64,
        serial: &str,
        query: u32,
        edit: Option<Edit>,
        on: bool,
        before_write: &Path,
    ) -> Result<(), String> {
        if !on {
            return Err(tr(
                "To read the aquastream XT, turn on “Mainboard and other sensor chips” on the Service page.",
            ));
        }
        let problem = watch.problem(serial);
        let reader = watch
            .readers
            .get_mut(serial)
            .filter(|reader| reader.input.is_some())
            .ok_or_else(|| {
                if problem.is_empty() {
                    tr("No matching aquastream XT is connected.")
                } else {
                    problem
                }
            })?;
        let Some(mut request) = self.reads.request(
            client,
            reader.found.clone(),
            query,
            Operation::settings(edit.is_some()),
            || tr("Waiting for the previous aquastream XT read to finish."),
        )?
        else {
            return Ok(());
        };
        let dir = folder(before_write, serial);
        let write = if let Some(edit) = edit {
            let (_, reviewed) = request.review(edit.read()).ok_or_else(stale_review)?;
            let after = reviewed.after(edit, &dir)?;
            Some((reviewed.settings, after))
        } else {
            None
        };
        request.start(|found, awake| {
            let worker = reader.input.as_mut().ok_or_else(stale_review)?;
            let (reply, answer) = mpsc::sync_channel(1);
            let task = match write {
                Some((reviewed, after)) => change::write(found, dir, reviewed, after, awake, reply),
                None => change::read(dir, reply),
            };
            worker.queue(task);
            Ok(SettingsRead {
                answer,
                since: Instant::now(),
            })
        })
    }

    pub fn left(&mut self, client: u64) {
        self.reads.left(client);
    }

    pub fn invalidate(&mut self) {
        self.reads.invalidate();
    }

    pub fn finish(&mut self, watch: &mut Watch) {
        for worker in watch.readers.values_mut().filter_map(|r| r.input.as_mut()) {
            worker.forget_tasks();
        }
        for read in self.reads.writes() {
            let _ = read.answer.recv_timeout(WRITE_WAIT);
        }
    }

    pub fn answers(&mut self, now: Instant) -> Vec<(u64, Event)> {
        let mut done = Vec::new();
        self.reads.poll(
            |read, writing| read.poll(now, writing),
            failed,
            |serial, client, query, result| {
                let (report, (undo, original), snapshot) = match result {
                    Ok((bytes, offers)) => match Settings::parse(bytes) {
                        Ok(settings) => {
                            let (undo, original) = *offers;
                            let report = Ok(hex::encode(settings.report()));
                            (
                                report,
                                *offers,
                                Some(Review {
                                    settings,
                                    undo,
                                    original,
                                }),
                            )
                        }
                        Err(error) => (Err(error.to_string()), (None, None), None),
                    },
                    Err(failure) => (Err(failure.clone().message()), (None, None), None),
                };
                done.push((
                    client,
                    Event::AquastreamXtSettings {
                        serial: serial.to_owned(),
                        query,
                        undo,
                        original,
                        report,
                    },
                ));
                snapshot
            },
        );
        done
    }
}
