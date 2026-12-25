use coldplate_engine::curve;
use coldplate_proto::octo::Setting;

use super::{CURVE_TOP, Controller, Drag};

impl Controller {
    pub(super) fn curve_pressed(&mut self, x: f32, y: f32) {
        let (Some(fan), Some(settings)) = (self.selected_fan(), &self.shown) else {
            return;
        };
        let (low, high) = self.curve_axis(settings, fan);
        let (width, height) = self.curve_plot;
        let to_x = |temperature: i32| (temperature as f32 / 100.0 - low) / (high - low) * width;
        let to_y = |power: i32| (1.0 - power as f32 / 100.0 / CURVE_TOP) * height;
        let (pointer_x, pointer_y) = (x * width, y * height);

        let nearest = Self::curve_of(settings, fan)
            .into_iter()
            .enumerate()
            .map(|(index, (temperature, power))| {
                let distance = (to_x(temperature) - pointer_x).hypot(to_y(power) - pointer_y);
                (index, distance)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let startup = to_x(settings.get(Setting::StartupTemperature(fan)));
        self.drag = match nearest {
            Some((index, distance)) if distance <= 16.0 => Some(Drag::Point(index)),
            _ if (startup - pointer_x).abs() <= 8.0 => Some(Drag::Start),
            _ => None,
        };
        self.dragged = None;
        self.held_axis = self.drag.map(|_| (low, high));
    }

    pub(super) fn curve_dragged(&mut self, x: f32, y: f32) {
        let (Some(_), Some(fan), Some(settings)) = (self.drag, self.selected_fan(), &self.shown)
        else {
            return;
        };
        let (low, high) = self.curve_axis(settings, fan);
        let temperature = ((low + x.clamp(0.0, 1.0) * (high - low)) * 100.0).round() as i32;
        let power = ((1.0 - y.clamp(0.0, 1.0)) * CURVE_TOP * 100.0).round() as i32;
        self.dragged = Some((
            temperature.clamp(curve::LOWEST, curve::HIGHEST),
            power.clamp(0, 10_000),
        ));
        self.refresh_curve();
    }

    pub(super) fn curve_released(&mut self) {
        let (drag, dragged) = (self.drag.take(), self.dragged.take());
        self.held_axis = None;
        if let (Some(drag), Some((temperature, power)), Some(fan), Some(settings)) =
            (drag, dragged, self.selected_fan(), &self.shown)
        {
            let changes = match drag {
                Drag::Start => vec![(Setting::StartupTemperature(fan), temperature)],
                Drag::Point(index) => {
                    let curve = Self::curve_of(settings, fan);
                    let (moved, at) = curve::with_point_at(&curve, index, (temperature, power));
                    self.choose_curve_point(at);
                    Self::curve_changes(fan, &curve, &moved)
                }
            };
            self.change_settings(&changes);
        }
        self.refresh_curve();
    }

    pub(super) fn choose_held_point(&mut self) {
        if let Some(Drag::Point(index)) = self.drag {
            self.choose_curve_point(index);
        }
    }

    pub(super) fn keep_held_point(&mut self, from: usize, to: usize) {
        if let Some(Drag::Point(held)) = &mut self.drag {
            *held = curve::place_after(*held, from, to);
        }
    }

    pub(super) fn let_go_of_curve(&mut self) {
        self.drag = None;
        self.dragged = None;
        self.held_axis = None;
    }
}
