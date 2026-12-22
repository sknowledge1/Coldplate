use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::state::SpeedHistory;
use coldplate_ipc::{Event, SpeedScale, SpeedScaleAction};
use coldplate_proto::octo::{FLOW_IN_HUNDREDTHS_FIRMWARE, Fan, Status};

use super::{Outcome, PageValues, Session, uses_of};
use crate::effects::{Note, Shown};
use crate::readings::SpeedInput;

const WEEK: u32 = 7 * 24 * 60 * 60;
const HOLD: usize = 10;

#[derive(Default)]
pub(super) struct Scales {
    inputs: Vec<SpeedInput>,
    octo: Option<(u32, u32)>,
    runs: HashMap<String, [u32; HOLD]>,
    shown: BTreeMap<String, SpeedScale>,
}

fn top(peak: u32) -> u32 {
    if peak == 0 {
        return 0;
    }
    [
        400, 600, 800, 1000, 1200, 1600, 2000, 2400, 3000, 4000, 5000, 6000, 8000, 10000, 12000,
        16000, 20000, 24000, 30000, 40000, 50000, 60000,
    ]
    .into_iter()
    .find(|&step| step * 100 >= peak.saturating_mul(105))
    .unwrap_or(70000)
}

fn observe(history: &mut SpeedHistory, run: &mut [u32; HOLD], rpm: u32) -> bool {
    run.rotate_left(1);
    run[HOLD - 1] = rpm;
    let held = run.iter().copied().min().unwrap_or_default();
    let raised = held > history.current;
    history.current = history.current.max(held);
    history.samples = history.samples.saturating_add(1);
    if history.samples >= WEEK && history.current > 0 {
        history.previous = history.current;
        history.current = 0;
        history.samples = 0;
        return true;
    }
    raised || history.samples.is_multiple_of(3600)
}

impl Session {
    pub(super) fn note_flow_scale(
        &mut self,
        serial: &str,
        firmware: u16,
        kept: Option<u16>,
        now: Instant,
    ) {
        if firmware != FLOW_IN_HUNDREDTHS_FIRMWARE
            || !self
                .state
                .stored
                .flow_scale_noted
                .insert(serial.to_string())
        {
            return;
        }
        self.state.touch(now);
        if kept != Some(firmware) {
            return;
        }
        let pages: Vec<&PageValues> = self.page_values.values().flatten().collect();
        let places = uses_of(&self.config, &pages, "octo/flow");
        if places.is_empty() {
            return;
        }
        // i18n: a line of the event log and a notification; {0} is a firmware version number, {1} lists places that use the value, such as a software sensor, a log, an export or the automation
        let text = trf(
            "On firmware {0}, Coldplate used to show the OCTO's flow ten times too high. It now shows a tenth of the earlier value. Check limits you chose for it. Used by: {1}",
            &[&firmware, &places.join(", ")],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &text);
        self.doer.notify(&Note {
            source: "service",
            // i18n: the title of a notification
            title: &tr("The OCTO's flow reading was corrected"),
            text: &text,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub fn speed_inputs(&mut self, inputs: Vec<SpeedInput>) {
        self.scales.inputs = inputs;
    }

    pub(super) fn prune_speed_inputs(&mut self, events: &mut Vec<Event>, reset_aquaero: bool) {
        let before = self.scales.inputs.len();
        self.scales.inputs.retain(|input| {
            let id = input.id.strip_prefix("host/");
            self.hardware
                .iter()
                .any(|sensor| Some(sensor.id.as_str()) == id)
        });
        if reset_aquaero {
            for input in &mut self.scales.inputs {
                input.shared = None;
            }
        }
        if self.scales.inputs.len() != before || reset_aquaero {
            self.refresh_scales();
            self.scales
                .runs
                .retain(|key, _| self.scales.shown.values().any(|scale| &scale.key == key));
            events.push(self.scales_event());
        }
    }

    pub(super) fn refresh_scales(&mut self) {
        self.update_scales(None, None);
    }

    fn update_scales(&mut self, status: Option<&Status>, now: Option<Instant>) {
        let mut runs = HashMap::new();
        let serial = self
            .device
            .as_ref()
            .map(|device| crate::readings::serial_id(&device.info.serial));
        let octo = Fan::all().filter_map(|fan| {
            let serial = serial.as_ref()?;
            let rpm = status.and_then(|status| {
                let live = status.fans[fan.index()];
                (!live.boosting && !live.no_speed).then_some(u32::from(live.rpm))
            });
            let mut speed = SpeedInput::new(format!("octo/fan{}/speed", fan.number()), rpm);
            speed.key = format!("octo/{serial}/fan{}", fan.number());
            Some(speed)
        });
        let mut shown = BTreeMap::new();
        let learning = now.filter(|_| !self.state.blocked());
        for input in octo.chain(self.scales.inputs.iter().cloned()) {
            let key = input.key;
            if let (Some(now), Some(rpm)) = (learning, input.rpm) {
                let history = self
                    .state
                    .stored
                    .speed_scales
                    .entry(key.clone())
                    .or_default();
                if !history.manual {
                    let mut run = self.scales.runs.remove(&key).unwrap_or_default();
                    if observe(history, &mut run, rpm) {
                        self.state.touch(now);
                    }
                    runs.insert(key.clone(), run);
                }
            }
            let history = self.state.stored.speed_scales.get(&key);
            let peak = history.map_or(0, |h| h.current.max(h.previous));
            let scale = SpeedScale {
                key,
                automatic: !history.is_some_and(|h| h.manual),
                peak,
                top: top(peak),
            };
            if let Some(shared) = input.shared {
                shown.insert(shared, scale.clone());
            }
            shown.insert(input.id, scale);
        }
        if now.is_some() {
            self.scales.runs = runs;
        }
        self.scales.shown = shown;
    }

    pub(super) fn scales_event(&self) -> Event {
        Event::SpeedScales {
            scales: self.scales.shown.clone(),
        }
    }

    pub(super) fn sample_scales(
        &mut self,
        status: Option<&Status>,
        now: Instant,
        events: &mut Vec<Event>,
    ) {
        let status = status.filter(|status| {
            self.device
                .as_ref()
                .is_some_and(|device| device.info.serial == status.serial_text())
        });
        let current = status.map(|s| (s.starts, s.uptime_deciseconds));
        if let (Some((starts, uptime)), Some((last, before))) = (current, self.scales.octo)
            && (starts != last || uptime <= before)
        {
            self.scales.runs.retain(|key, _| !key.starts_with("octo/"));
        }
        self.scales.octo = current;
        let old = std::mem::take(&mut self.scales.shown);
        self.update_scales(status, Some(now));
        if old != self.scales.shown {
            events.push(self.scales_event());
        }
    }

    pub(super) fn set_speed_scale(&mut self, key: String, action: SpeedScaleAction) -> Outcome {
        if !self.scales.shown.values().any(|scale| scale.key == key) {
            return Outcome::failed(tr("This speed reading is no longer available."));
        }
        if self.state.blocked() {
            return Outcome::failed(tr(
                "Restore the service state before changing the speed scale.",
            ));
        }
        let previous = self.state.stored.speed_scales.get(&key).cloned();
        let mut history = previous.clone().unwrap_or_default();
        match action {
            SpeedScaleAction::Automatic => history.manual = false,
            SpeedScaleAction::Manual => history.manual = true,
            SpeedScaleAction::Reset => {
                history = SpeedHistory {
                    manual: history.manual,
                    ..SpeedHistory::default()
                }
            }
        }
        self.state.stored.speed_scales.insert(key.clone(), history);
        if let Err(error) = self.state.save_durable() {
            if let Some(before) = previous {
                self.state.stored.speed_scales.insert(key, before);
            } else {
                self.state.stored.speed_scales.remove(&key);
            }
            return Outcome::failed(trf("Cannot save the speed scale: {0}", &[&error]));
        }
        self.scales.runs.remove(&key);
        self.refresh_scales();
        Outcome::done(vec![self.scales_event()])
    }

    pub(super) fn break_speed_runs(&mut self) {
        self.scales.runs.clear();
        self.scales.octo = None;
    }
}
