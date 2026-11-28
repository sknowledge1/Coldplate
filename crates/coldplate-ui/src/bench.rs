use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use clap::ValueEnum;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalSize, RenderingState, Timer, TimerMode};

use crate::{AppWindow, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Scenario {
    #[value(help = "Fan page sliding up and down, as when scrolling")]
    Scroll,
    #[value(help = "Fan page with its history chart panning")]
    Chart,
    #[value(help = "Overview page with one widget moving, as when dragging")]
    Drag,
    #[value(help = "Overview page with every chart and gauge changing each frame")]
    Live,
    #[value(help = "Fan page in a window that keeps changing size")]
    Resize,
    #[value(help = "Fan page with nothing changing")]
    Idle,
}

impl Scenario {
    fn page(self) -> Page {
        match self {
            Self::Scroll | Self::Chart | Self::Resize | Self::Idle => Page::Fans,
            Self::Drag | Self::Live => Page::Overview,
        }
    }

    fn motion(self) -> i32 {
        match self {
            Self::Idle | Self::Resize => 0,
            Self::Scroll => 1,
            Self::Drag => 2,
            Self::Chart => 3,
            Self::Live => 4,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Scroll => "scroll",
            Self::Chart => "chart",
            Self::Drag => "drag",
            Self::Live => "live",
            Self::Resize => "resize",
            Self::Idle => "idle",
        }
    }
}

const WARM_UP: Duration = Duration::from_millis(1500);
const RESIZE_STEP: Duration = Duration::from_millis(2);
const RESIZE_CYCLE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Recording {
    active: Cell<bool>,
    frames: RefCell<Vec<Instant>>,
    render: RefCell<Vec<Duration>>,
    render_start: Cell<Option<Instant>>,
}

pub struct Bench {
    scenario: Scenario,
    seconds: f32,
    recording: Rc<Recording>,
    _resize: Option<Timer>,
}

fn resize_target(elapsed: Duration) -> LogicalSize {
    let turn = elapsed.as_secs_f32() / RESIZE_CYCLE.as_secs_f32() * std::f32::consts::TAU;
    let swing = (1.0 - turn.cos()) / 2.0;
    LogicalSize::new(1200.0 + 1000.0 * swing, 800.0 + 500.0 * swing)
}

pub fn start(window: &AppWindow, scenario: Scenario, seconds: f32) -> Bench {
    window.set_page(scenario.page());
    window.set_bench(scenario.motion());
    if scenario != Scenario::Resize {
        window.window().set_fullscreen(true);
    }

    let recording = Rc::new(Recording::default());

    window.window().on_winit_window_event({
        let recording = recording.clone();
        move |_, event| {
            if matches!(event, WindowEvent::RedrawRequested) && recording.active.get() {
                recording.frames.borrow_mut().push(Instant::now());
            }
            EventResult::Propagate
        }
    });

    let _ = window.window().set_rendering_notifier({
        let recording = recording.clone();
        move |state, _| match state {
            RenderingState::BeforeRendering => {
                recording.render_start.set(Some(Instant::now()));
            }
            RenderingState::AfterRendering => {
                if let Some(start) = recording.render_start.take()
                    && recording.active.get()
                {
                    recording.render.borrow_mut().push(start.elapsed());
                }
            }
            _ => {}
        }
    });

    let resize = (scenario == Scenario::Resize).then(|| {
        let timer = Timer::default();
        let weak = window.as_weak();
        let started = Instant::now();
        timer.start(TimerMode::Repeated, RESIZE_STEP, move || {
            if let Some(window) = weak.upgrade() {
                window.window().set_size(resize_target(started.elapsed()));
            }
        });
        timer
    });

    Timer::single_shot(WARM_UP, {
        let recording = recording.clone();
        move || recording.active.set(true)
    });
    Timer::single_shot(WARM_UP + Duration::from_secs_f32(seconds), {
        let recording = recording.clone();
        move || {
            recording.active.set(false);
            let _ = slint::quit_event_loop();
        }
    });

    Bench {
        scenario,
        seconds,
        recording,
        _resize: resize,
    }
}

fn percentile(sorted: &[f32], fraction: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (fraction * sorted.len() as f32).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn milliseconds(durations: impl Iterator<Item = Duration>) -> Vec<f32> {
    let mut values: Vec<f32> = durations.map(|d| d.as_secs_f32() * 1000.0).collect();
    values.sort_by(f32::total_cmp);
    values
}

impl Bench {
    pub fn report(&self, window: &AppWindow, renderer: &str, refresh_hz: f32) -> String {
        let frames = self.recording.frames.borrow();
        let intervals = milliseconds(frames.windows(2).map(|pair| pair[1] - pair[0]));
        let render = milliseconds(self.recording.render.borrow().iter().copied());

        let refresh_ms = 1000.0 / refresh_hz;
        let late = intervals
            .iter()
            .filter(|&&ms| ms > 1.5 * refresh_ms)
            .count();
        let size = window.window().size();
        let render_stats = if render.is_empty() {
            "null".to_string()
        } else {
            format!(
                "{{\"p50\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
                percentile(&render, 0.50),
                percentile(&render, 0.99),
                percentile(&render, 1.0)
            )
        };

        format!(
            "{{\"renderer\":\"{renderer}\",\"scenario\":\"{}\",\"width\":{},\"height\":{},\
             \"scale\":{:.2},\"seconds\":{:.1},\"frames\":{},\"fps\":{:.1},\
             \"interval_ms\":{{\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}},\
             \"late\":{late},\"render_ms\":{render_stats}}}",
            self.scenario.name(),
            size.width,
            size.height,
            window.window().scale_factor(),
            self.seconds,
            frames.len(),
            frames.len() as f32 / self.seconds,
            percentile(&intervals, 0.50),
            percentile(&intervals, 0.95),
            percentile(&intervals, 0.99),
            percentile(&intervals, 1.0),
        )
    }
}
