use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Beat {
    pub every: Duration,
    pub steps: u32,
}

pub const BLINK: Beat = Beat {
    every: Duration::from_millis(200),
    steps: 8,
};
pub const TURN: Beat = Beat {
    every: Duration::from_millis(50),
    steps: 40,
};
const FAINTEST: f32 = 0.4;

pub struct Pulse {
    beat: Beat,
    origin: Duration,
    count: u32,
    next: u32,
}

impl Pulse {
    pub fn new(beat: Beat) -> Self {
        Self {
            beat,
            origin: Duration::ZERO,
            count: 0,
            next: 0,
        }
    }

    pub fn step(&self) -> u32 {
        self.count % self.beat.steps
    }

    pub fn drawn(&mut self, now: Duration) -> Duration {
        let cycle = self.beat.every * self.beat.steps;
        if now > self.due(self.count) + cycle {
            self.origin = now;
            self.count = 0;
        }
        let passed = now.saturating_sub(self.origin).as_nanos() / self.beat.every.as_nanos();
        self.next = self.count.max(passed as u32) + 1;
        self.due(self.next).saturating_sub(now)
    }

    pub fn advance(&mut self) {
        self.count = self.next;
    }

    fn due(&self, count: u32) -> Duration {
        self.origin + self.beat.every * count
    }
}

pub fn blink_opacity(step: u32) -> f32 {
    let half = BLINK.steps / 2;
    1.0 - (1.0 - FAINTEST) * (half - step.abs_diff(half)) as f32 / half as f32
}

pub fn turn_degrees(step: u32) -> f32 {
    360.0 * step as f32 / TURN.steps as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    fn shown_at(pulse: &mut Pulse, now: Duration) -> (u32, Duration) {
        let wait = pulse.drawn(now);
        (pulse.step(), wait)
    }

    #[test]
    fn a_blink_fades_evenly_to_two_fifths_and_back_in_1600_ms() {
        let shades: Vec<i32> = (0..BLINK.steps)
            .map(|step| (blink_opacity(step) * 100.0).round() as i32)
            .collect();
        assert_eq!(shades, [100, 85, 70, 55, 40, 55, 70, 85]);
        assert_eq!(BLINK.every * BLINK.steps, ms(1600));
    }

    #[test]
    fn a_turn_takes_two_seconds() {
        assert_eq!(turn_degrees(0), 0.0);
        assert_eq!(turn_degrees(TURN.steps / 4), 90.0);
        assert_eq!(TURN.every * TURN.steps, ms(2000));
    }

    #[test]
    fn a_late_picture_does_not_shift_the_steps() {
        let mut pulse = Pulse::new(BLINK);
        assert_eq!(shown_at(&mut pulse, ms(0)), (0, ms(200)));
        pulse.advance();
        assert_eq!(shown_at(&mut pulse, ms(260)), (1, ms(140)));
        pulse.advance();
        assert_eq!(shown_at(&mut pulse, ms(1050)), (2, ms(150)));
        pulse.advance();
        assert_eq!(shown_at(&mut pulse, ms(1200)), (6, ms(200)));
    }

    #[test]
    fn a_timer_that_fires_early_still_brings_the_next_step() {
        let mut pulse = Pulse::new(BLINK);
        pulse.drawn(ms(0));
        pulse.advance();
        assert_eq!(shown_at(&mut pulse, ms(199)), (1, ms(201)));
    }

    #[test]
    fn an_alarm_after_a_pause_starts_at_full_brightness() {
        let mut pulse = Pulse::new(BLINK);
        pulse.drawn(ms(0));
        for now in [200, 400, 600] {
            pulse.advance();
            pulse.drawn(ms(now));
        }
        pulse.advance();
        assert_eq!(pulse.step(), BLINK.steps / 2);
        assert_eq!(shown_at(&mut pulse, ms(60_030)), (0, ms(200)));
        pulse.advance();
        assert_eq!(shown_at(&mut pulse, ms(60_230)), (1, ms(200)));
    }
}
