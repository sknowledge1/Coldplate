use coldplate_proto::octo::{
    Alarms, CurvePoint, Fan, Override, Setting, Settings, SoftwareSensor, SoftwareSensorValue,
    TemperatureSensor,
};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TargetController {
    memory: i32,
    integral: i32,
    loops: u32,
    held: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gains {
    pub p: i32,
    pub i: i32,
    pub d: i32,
    pub reset: i32,
    pub hysteresis: i32,
}

impl Gains {
    fn of(settings: &Settings, fan: Fan) -> Self {
        Self {
            p: settings.get(Setting::FactorP(fan)),
            i: settings.get(Setting::FactorI(fan)),
            d: settings.get(Setting::FactorD(fan)),
            reset: settings.get(Setting::ResetTime(fan)),
            hysteresis: settings.get(Setting::Hysteresis(fan)),
        }
    }
}

impl TargetController {
    pub const LOOPS_PER_SECOND: u32 = 40;
    const INTEGRAL_FULL: i32 = 10_000 * 131_072;

    fn integral_part(&self) -> i32 {
        self.integral / 131_072
    }

    pub fn run_loop(&mut self, error: i32, gains: Gains) {
        // The firmware's 32-bit sum wraps too: held at 100 %, the I part can drop to 0.
        self.integral = self
            .integral
            .wrapping_add(gains.i.wrapping_mul(error))
            .clamp(0, Self::INTEGRAL_FULL);
        let every = u32::try_from(gains.reset.max(1)).unwrap_or(1);
        if self.loops.is_multiple_of(every) {
            self.memory = error - self.memory;
        }
        self.loops = self.loops.wrapping_add(1);
        if error.abs() >= gains.hysteresis {
            self.held = self.worked_out(error, gains);
        }
    }

    fn worked_out(&self, error: i32, gains: Gains) -> i32 {
        // Wraps in 32 bits as the firmware does; a wrong output here is the device's own.
        let pd = 16_i32
            .wrapping_mul(gains.p)
            .wrapping_mul(error)
            .wrapping_add(gains.d.wrapping_mul(self.memory));
        ((pd >> 12) + self.integral_part()).clamp(0, 10_000)
    }

    pub fn output(&self, error: i32, gains: Gains) -> i32 {
        if error.abs() < gains.hysteresis {
            self.held
        } else {
            self.worked_out(error, gains)
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Memory {
    running: bool,
    target: TargetController,
    controller: f32,
    output: f32,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            running: true,
            target: TargetController::default(),
            controller: 0.0,
            output: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SoftwareSensors {
    values: [Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ages: [u32; SoftwareSensor::COUNT],
}

impl SoftwareSensors {
    pub const KEPT: u32 = 15_000;

    pub fn supply(&mut self, values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT]) {
        for ((kept, age), value) in self.values.iter_mut().zip(&mut self.ages).zip(values) {
            if value.is_some() {
                *kept = *value;
                *age = 0;
            }
        }
    }

    pub fn pass(&mut self, milliseconds: u32) {
        for (kept, age) in self.values.iter_mut().zip(&mut self.ages) {
            *age = age.saturating_add(milliseconds);
            if *age >= Self::KEPT {
                *kept = None;
            }
        }
    }

    pub fn values(&self) -> [Option<SoftwareSensorValue>; SoftwareSensor::COUNT] {
        self.values
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drive {
    pub controller: f32,
    pub output: f32,
    pub boosting: bool,
}

#[derive(Default)]
pub struct Firmware {
    memory: [Memory; Fan::COUNT],
    alarms_seen: u16,
}

fn on_curve(points: &[(f32, f32)], at: f32) -> f32 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    if at <= first.0 {
        return first.1;
    }
    if at >= last.0 {
        return last.1;
    }
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if at <= x1 {
            let span = (x1 - x0).max(f32::EPSILON);
            return y0 + (y1 - y0) * (at - x0) / span;
        }
    }
    last.1
}

impl Firmware {
    pub fn step(
        &mut self,
        settings: &Settings,
        source: &dyn Fn(i32) -> Option<f32>,
        overrides: &[Override; Fan::COUNT],
        turning: [bool; Fan::COUNT],
    ) -> [Drive; Fan::COUNT] {
        let mut drives = [None; Fan::COUNT];
        for fan in Fan::all() {
            if settings.get(Setting::Mode(fan)) < 3 {
                drives[fan.index()] = Some(self.own(fan, settings, source, overrides[fan.index()]));
            }
        }
        let mut result = [Drive::default(); Fan::COUNT];
        for fan in Fan::all() {
            let mut leader = fan;
            let mut found = drives[leader.index()];
            for _ in 0..Fan::COUNT {
                if found.is_some() {
                    break;
                }
                let next = settings.get(Setting::Mode(leader)) - 3;
                match usize::try_from(next).ok().and_then(Fan::new) {
                    Some(next) => leader = next,
                    None => break,
                }
                found = drives[leader.index()];
            }
            let memory = &self.memory[fan.index()];
            result[fan.index()] = found.unwrap_or(Drive {
                controller: memory.controller,
                output: memory.output,
                boosting: false,
            });
        }
        for fan in Fan::all() {
            let index = fan.index();
            let memory = &mut self.memory[index];
            let drive = &mut result[index];
            memory.controller = drive.controller;
            memory.output = drive.output;
            drive.boosting = settings.get(Setting::StartBoost(fan)) != 0
                && drive.output > 0.0
                && !turning[index];
            if drive.boosting {
                drive.output = 100.0;
            }
        }
        result
    }

    fn own(
        &mut self,
        fan: Fan,
        settings: &Settings,
        source: &dyn Fn(i32) -> Option<f32>,
        over: Override,
    ) -> Drive {
        let get = |setting: Setting| settings.get(setting) as f32 / 100.0;
        let memory = &mut self.memory[fan.index()];
        let laid_over = |controller: f32| {
            ((controller + f32::from(over.output_offset) / 100.0) * f32::from(over.output_scale)
                / 1000.0)
                .clamp(0.0, 100.0)
        };
        let mode = settings.get(Setting::Mode(fan));
        if mode == 0 {
            let controller =
                laid_over(get(Setting::PowerPreset(fan)) + f32::from(over.input_offset) / 100.0);
            memory.running = controller > 0.0;
            return Drive {
                controller,
                output: controller,
                boosting: false,
            };
        }
        let measured = source(settings.get(Setting::Source(fan)))
            .map(|value| value + f32::from(over.input_offset) / 100.0);
        let Some(measured) = measured else {
            let fallback = get(Setting::FallbackPower(fan));
            memory.running = fallback > 0.0;
            return Drive {
                controller: fallback,
                output: fallback,
                boosting: false,
            };
        };
        let controller = if mode == 1 {
            let gains = Gains::of(settings, fan);
            let error =
                (measured * 100.0).round() as i32 - settings.get(Setting::TargetTemperature(fan));
            for _ in 0..TargetController::LOOPS_PER_SECOND {
                memory.target.run_loop(error, gains);
            }
            memory.target.output(error, gains) as f32 / 100.0
        } else {
            let points: Vec<(f32, f32)> = CurvePoint::all()
                .map(|point| {
                    (
                        get(Setting::CurveTemperature(fan, point)),
                        get(Setting::CurvePower(fan, point)),
                    )
                })
                .collect();
            let asked = on_curve(&points, measured);
            let starts = memory.running || measured >= get(Setting::StartupTemperature(fan));
            if asked > 0.0 && starts { asked } else { 0.0 }
        };
        let controller = laid_over(controller);
        memory.running = controller > 0.0;
        let (minimum, maximum) = (
            get(Setting::MinimumPower(fan)),
            get(Setting::MaximumPower(fan)),
        );
        let output = if controller > 0.0 {
            minimum + controller * (maximum - minimum) / 100.0
        } else if settings.get(Setting::HoldMinimumPower(fan)) != 0 {
            minimum
        } else {
            0.0
        };
        Drive {
            controller,
            output,
            boosting: false,
        }
    }

    pub fn alarms(
        &mut self,
        settings: &Settings,
        temperatures: [Option<f32>; TemperatureSensor::COUNT],
        flow: f32,
        drives: &[Drive; Fan::COUNT],
        turning: [bool; Fan::COUNT],
    ) -> (Alarms, Alarms) {
        let on = |setting: Setting| settings.get(setting) != 0;
        let mut switched = 0u16;
        let mut now = 0u16;
        for fan in Fan::all() {
            if on(Setting::FanSpeedAlarm(fan)) {
                switched |= 1 << fan.index();
                if drives[fan.index()].output > 0.0 && !turning[fan.index()] {
                    now |= 1 << fan.index();
                }
            }
        }
        for sensor in TemperatureSensor::all() {
            if on(Setting::TemperatureAlarm(sensor)) {
                let bit = 1 << (8 + sensor.index());
                switched |= bit;
                let limit = settings.get(Setting::TemperatureAlarmLimit(sensor)) as f32 / 100.0;
                if temperatures[sensor.index()].is_some_and(|value| value > limit) {
                    now |= bit;
                }
            }
        }
        if on(Setting::FlowAlarm) {
            switched |= 1 << 12;
            if flow < settings.get(Setting::FlowAlarmLimit) as f32 / 10.0 {
                now |= 1 << 12;
            }
        }
        self.alarms_seen = (self.alarms_seen | now) & switched;
        (Alarms(now), Alarms(self.alarms_seen))
    }
}
