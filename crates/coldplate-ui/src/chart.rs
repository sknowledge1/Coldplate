use std::fmt::Write as _;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct History {
    pub area: String,
    pub line: String,
    pub lone: String,
    pub pan_max: f32,
}

fn thinned(values: &[Option<f32>], count: usize) -> Vec<Option<f32>> {
    let mut thin: Vec<Option<f32>> = values
        .rchunks(count)
        .map(|chunk| {
            let (sum, measured) = chunk
                .iter()
                .flatten()
                .fold((0.0, 0), |(sum, measured), value| {
                    (sum + value, measured + 1)
                });
            if measured == 0 {
                None
            } else {
                Some(sum / measured as f32)
            }
        })
        .collect();
    thin.reverse();
    thin
}

pub fn history(
    values: impl IntoIterator<Item = Option<f32>>,
    maximum: f32,
    width: f32,
    height: f32,
    visible: usize,
) -> History {
    let mut values: Vec<Option<f32>> = values.into_iter().collect();
    let mut step = width / (visible.max(2) - 1) as f32;
    let per_point = (1.0 / step.max(f32::MIN_POSITIVE)).floor().clamp(1.0, 64.0) as usize;
    if per_point > 1 {
        values = thinned(&values, per_point);
        step *= per_point as f32;
    }
    let total = values.len().saturating_sub(1) as f32 * step;
    let offset = (width - total).max(0.0);

    let mut area = String::with_capacity(values.len() * 16);
    let mut line = String::with_capacity(values.len() * 16);
    let mut lone = String::new();
    let mut in_run = false;
    let mut last_x = 0.0;
    for (index, value) in values.iter().enumerate() {
        let x = offset + index as f32 * step;
        match value {
            Some(value) => {
                let y = height * (1.0 - (value / maximum.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0));
                if in_run {
                    let _ = write!(line, "L{x:.1} {y:.1} ");
                    let _ = write!(area, "L{x:.1} {y:.1} ");
                } else {
                    let _ = write!(line, "M{x:.1} {y:.1} ");
                    let _ = write!(area, "M{x:.1} {height:.1} L{x:.1} {y:.1} ");
                    in_run = true;
                    if values.get(index + 1).is_none_or(Option::is_none) {
                        let x = x.min(total.max(width) - 3.0);
                        let y = y.clamp(2.0, (height - 3.0).max(2.0));
                        let (left, right, top, bottom) = (x - 1.0, x + 1.0, y - 1.0, y + 1.0);
                        let _ = write!(
                            lone,
                            "M{left:.1} {top:.1} L{right:.1} {top:.1} L{right:.1} {bottom:.1} L{left:.1} {bottom:.1} Z "
                        );
                    }
                }
                last_x = x;
            }
            None => {
                if in_run {
                    let _ = write!(area, "L{last_x:.1} {height:.1} Z ");
                    in_run = false;
                }
            }
        }
    }
    if in_run {
        let _ = write!(area, "L{last_x:.1} {height:.1} Z ");
    }
    History {
        area,
        line,
        lone,
        pan_max: (total - width).max(0.0),
    }
}

pub fn curve(points: &[(f32, f32)], width: f32, height: f32) -> (String, String) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return (String::new(), String::new());
    };
    let mut line = String::new();
    for (index, (x, y)) in points.iter().enumerate() {
        let command = if index == 0 { 'M' } else { 'L' };
        let _ = write!(line, "{command}{:.1} {:.1} ", x * width, y * height);
    }
    let area = format!(
        "{line}L{:.1} {height:.1} L{:.1} {height:.1} Z",
        last.0 * width,
        first.0 * width
    );
    (area, line)
}

pub fn tick_values(low: f32, high: f32, most: usize) -> Vec<f32> {
    let span = high - low;
    if span <= 0.0 || most == 0 {
        return Vec::new();
    }
    let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0]
        .into_iter()
        .find(|step| span / step <= most as f32)
        .unwrap_or(span);
    let first = (low / step).ceil();
    let mut ticks: Vec<f32> = Vec::new();
    for index in 0..=most + 1 {
        let value = (first + index as f32) * step;
        if !value.is_finite() || value > high + 1e-3 {
            break;
        }
        if ticks.last().is_some_and(|last| value <= *last) {
            return Vec::new();
        }
        ticks.push(value);
    }
    ticks
}
