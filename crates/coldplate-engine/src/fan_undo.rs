use std::time::{Duration, Instant};

use coldplate_ipc::octo::fan_of;
use coldplate_proto::octo::{Difference, Fan, Setting, Settings};

use crate::fans::follows_itself;

const ONE_CHANGE: Duration = Duration::from_secs(3);

pub struct FanUndo {
    profile: i32,
    changes: Vec<Difference>,
    at: Instant,
    automatic_scales: Vec<(Fan, String)>,
}

impl FanUndo {
    pub fn after(
        last: Option<Self>,
        before: &Settings,
        now: &Settings,
        at: Instant,
    ) -> Option<Self> {
        let mut changes = before.differences(now);
        let mut automatic_scales = Vec::new();
        let on_fan_pages = |change: &Difference| {
            fan_of(change.setting).is_some() && !matches!(change.setting, Setting::FanSpeedAlarm(_))
        };
        if changes.is_empty() || !changes.iter().all(on_fan_pages) {
            return last;
        }
        if let Some(last) = last.filter(|last| last.holds(before)) {
            let of = |setting| changes.iter().find(|change| change.setting == setting);
            let undone = last.changes.len() == changes.len()
                && last
                    .changes
                    .iter()
                    .all(|was| of(was.setting).is_some_and(|change| change.to == was.from));
            if undone {
                return (!last.automatic_scales.is_empty()).then(|| Self {
                    changes: Vec::new(),
                    ..last
                });
            }
            let scales = last.automatic_scales.iter();
            let same = last
                .changes
                .iter()
                .map(|was| was.setting)
                .chain(scales.map(|&(fan, _)| Setting::ChartMaximumSpeed(fan)))
                .any(|setting| of(setting).is_some());
            if same && at.duration_since(last.at) < ONE_CHANGE {
                let mut first = before.clone();
                for (setting, value) in last.first() {
                    first.set(setting, value).ok()?;
                }
                changes = first.differences(now);
                automatic_scales = last.automatic_scales;
            }
        }
        (!changes.is_empty() || !automatic_scales.is_empty()).then(|| Self {
            profile: now.get(Setting::ActiveProfile),
            changes,
            at,
            automatic_scales,
        })
    }

    pub fn ended_automatic_scales(
        step: Option<Self>,
        now: &Settings,
        at: Instant,
        scales: Vec<(Fan, String)>,
    ) -> Self {
        let mut step = step.unwrap_or_else(|| Self {
            profile: now.get(Setting::ActiveProfile),
            changes: Vec::new(),
            at,
            automatic_scales: Vec::new(),
        });
        for scale in scales {
            if !step.automatic_scales.contains(&scale) {
                step.automatic_scales.push(scale);
            }
        }
        step
    }

    pub fn automatic_scales(&self) -> impl Iterator<Item = &str> {
        self.automatic_scales.iter().map(|(_, key)| key.as_str())
    }

    fn holds(&self, settings: &Settings) -> bool {
        settings.get(Setting::ActiveProfile) == self.profile
            && self
                .changes
                .iter()
                .all(|change| settings.get(change.setting) == change.to)
    }

    pub fn back(&self, settings: &Settings) -> Option<Vec<(Setting, i32)>> {
        let mut after = settings.clone();
        for (setting, value) in self.first() {
            after.set(setting, value).ok()?;
        }
        let ring = Fan::all().any(|fan| follows_itself(&after, fan, after.get(Setting::Mode(fan))));
        (self.holds(settings) && !ring).then(|| self.first())
    }

    fn first(&self) -> Vec<(Setting, i32)> {
        let changes = self.changes.iter();
        changes
            .map(|change| (change.setting, change.from))
            .collect()
    }

    pub fn offered(&self, settings: &Settings, fan: Fan) -> bool {
        let changed = self.changes.iter().filter_map(|c| fan_of(c.setting));
        let scaled = self.automatic_scales.iter().map(|&(scaled, _)| scaled);
        changed.chain(scaled).any(|touched| touched == fan) && self.back(settings).is_some()
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        CurvePoint, FanMode, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION,
    };

    use super::*;

    fn blank() -> Settings {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn with(settings: &Settings, changes: &[(Setting, i32)]) -> Settings {
        let mut settings = settings.clone();
        for &(setting, value) in changes {
            settings.set(setting, value).unwrap();
        }
        settings
    }

    #[test]
    fn a_dragged_slider_is_one_step_and_the_way_back_is_none() {
        let fan = Fan::from_number(3).unwrap();
        let power = Setting::PowerPreset(fan);
        let start = blank();
        let [half, more, most] = [5100, 6200, 7300].map(|value| with(&start, &[(power, value)]));
        let at = Instant::now();
        let soon = at + Duration::from_secs(1);
        let later = soon + ONE_CHANGE;

        let step = FanUndo::after(None, &start, &half, at);
        let scales = vec![(fan, "scale".to_string())];
        let step = FanUndo::ended_automatic_scales(step, &half, at, scales);
        let step = FanUndo::after(Some(step), &half, &more, soon).unwrap();
        assert!(step.automatic_scales().eq(["scale"]));
        assert_eq!(step.first(), [(power, start.get(power))]);
        assert!(step.offered(&more, fan));
        assert!(!step.offered(&more, Fan::from_number(4).unwrap()));
        assert!(!step.offered(&most, fan));
        let other_profile = with(&more, &[(Setting::ActiveProfile, 3)]);
        assert!(!step.offered(&other_profile, fan));

        let step = FanUndo::after(Some(step), &more, &most, later).unwrap();
        assert!(
            step.automatic_scales().next().is_none(),
            "a later change keeps Manual"
        );
        assert_eq!(step.first(), [(power, 6200)]);
        assert!(FanUndo::after(Some(step), &most, &more, later + ONE_CHANGE).is_none());
    }

    #[test]
    fn an_ended_automatic_scale_alone_can_be_undone() {
        let [three, four] = [3, 4].map(|number| Fan::from_number(number).unwrap());
        let start = blank();
        let scales = vec![(three, "scale".to_string())];
        let step = FanUndo::ended_automatic_scales(None, &start, Instant::now(), scales);
        assert!(step.offered(&start, three));
        assert!(!step.offered(&start, four));
        assert_eq!(step.back(&start), Some(Vec::new()));
        assert!(step.automatic_scales().eq(["scale"]));

        let top = Setting::ChartMaximumSpeed(three);
        let mut stepped = start.clone();
        stepped.set(top, 2100).unwrap();
        let step = FanUndo::after(Some(step), &start, &stepped, Instant::now()).unwrap();
        assert_eq!(step.back(&stepped), Some(vec![(top, start.get(top))]));
        assert!(step.automatic_scales().eq(["scale"]), "one quick change");

        let step = FanUndo::after(Some(step), &stepped, &start, Instant::now()).unwrap();
        assert!(
            step.offered(&start, three),
            "the speed is back, not the scale"
        );
        assert_eq!(step.back(&start), Some(Vec::new()));
        assert!(step.automatic_scales().eq(["scale"]));
    }

    #[test]
    fn a_fan_is_not_put_back_into_a_ring() {
        let [one, three] = [1, 3].map(|number| Fan::from_number(number).unwrap());
        let follow = |fan: Fan| i32::from(FanMode::Follows(fan));
        let start = with(&blank(), &[(Setting::Mode(one), follow(three))]);
        let preset = with(&start, &[(Setting::Mode(one), 0)]);
        let step = FanUndo::after(None, &start, &preset, Instant::now()).unwrap();
        assert!(step.offered(&preset, one));
        let taken = with(&preset, &[(Setting::Mode(three), follow(one))]);
        assert!(!step.offered(&taken, one));
        assert!(step.back(&taken).is_none());
    }

    #[test]
    fn only_settings_of_the_fan_pages_make_a_step() {
        let fan = Fan::from_number(1).unwrap();
        let start = blank();
        let curve = CurvePoint::all().map(|point| (Setting::CurvePower(fan, point), 4321));
        let made = with(&start, &curve.collect::<Vec<_>>());
        let at = Instant::now();
        let step = FanUndo::after(None, &start, &made, at);
        let alarm = Setting::FanSpeedAlarm(fan);
        let watched = with(&made, &[(alarm, 1 - made.get(alarm))]);
        let step = FanUndo::after(step, &made, &watched, at).unwrap();
        assert!(step.offered(&watched, fan));
        let kept = with(&start, &[(alarm, 1 - made.get(alarm))]);
        assert_eq!(with(&watched, &step.first()), kept);
    }
}
