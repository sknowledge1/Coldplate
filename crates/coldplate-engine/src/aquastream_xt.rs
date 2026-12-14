use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use coldplate_device::aquastream_xt::AquastreamXt;
use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{Event, HostSensorInfo, Unit, hex};
use coldplate_proto::aquastream_xt::{Settings, Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::{Source, SpeedInput, serial_id};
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
    let source = Source::aquastream_xt(serial);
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
    client: u64,
    serial: String,
    query: u32,
    answer: Receiver<Result<Vec<u8>, String>>,
    since: Instant,
}

#[derive(Default)]
pub(crate) struct SettingsReads(Vec<SettingsRead>);

impl SettingsReads {
    pub fn start(
        &mut self,
        watch: &mut Watch,
        client: u64,
        serial: &str,
        query: u32,
        on: bool,
    ) -> Result<(), String> {
        if !on {
            return Err(tr(
                "To read the aquastream XT, turn on “Mainboard and other sensor chips” on the Service page.",
            ));
        }
        if self
            .0
            .iter()
            .any(|read| read.client == client && read.serial == serial)
        {
            return Err(tr("Waiting for the previous aquastream XT read to finish."));
        }
        let problem = watch.problem(serial);
        let worker = watch
            .readers
            .get_mut(serial)
            .and_then(|reader| reader.input.as_mut())
            .ok_or_else(|| {
                if problem.is_empty() {
                    tr("No matching aquastream XT is connected.")
                } else {
                    problem
                }
            })?;
        let (reply, answer) = mpsc::sync_channel(1);
        worker.queue_settings(reply);
        self.0.push(SettingsRead {
            client,
            serial: serial.to_owned(),
            query,
            answer,
            since: Instant::now(),
        });
        Ok(())
    }

    pub fn left(&mut self, client: u64) {
        self.0.retain(|read| read.client != client);
    }

    pub fn answers(&mut self, now: Instant) -> Vec<(u64, Event)> {
        let mut done = Vec::new();
        self.0.retain(|read| {
            let report = match read.answer.try_recv() {
                Ok(reply) => reply.and_then(|bytes| {
                    Settings::parse(&bytes)
                        .map(|settings| hex::encode(settings.report()))
                        .map_err(|error| error.to_string())
                }),
                Err(TryRecvError::Disconnected) => Err(tr(
                    "The aquastream XT connection changed during the read. Read again.",
                )),
                Err(TryRecvError::Empty) if now.saturating_duration_since(read.since) > STALE => {
                    Err(tr("The aquastream XT did not answer. Read again."))
                }
                Err(TryRecvError::Empty) => return true,
            };
            done.push((
                read.client,
                Event::AquastreamXtSettings {
                    serial: read.serial.clone(),
                    query: read.query,
                    report,
                },
            ));
            false
        });
        done
    }
}
