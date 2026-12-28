use slint::{Model, ModelRc, VecModel};

slint::include_modules!();

fn fill<T: Clone + PartialEq + 'static>(
    shown: &ModelRc<T>,
    now: &mut ModelRc<T>,
    same: impl Fn(&T, &mut T) -> bool,
) {
    let Some(model) = shown.as_any().downcast_ref::<VecModel<T>>() else {
        return;
    };
    let old: Vec<T> = model.iter().collect();
    let mut rows: Vec<T> = now.iter().collect();
    if old.len() != rows.len() || !old.iter().zip(&mut rows).all(|(old, row)| same(old, row)) {
        return;
    }
    for (place, (old, row)) in old.iter().zip(rows).enumerate() {
        if *old != row {
            model.set_row_data(place, row);
        }
    }
    *now = shown.clone();
}

fn same_setting(old: &PropRow, row: &mut PropRow) -> bool {
    if old.choices.iter().eq(row.choices.iter()) {
        row.choices = old.choices.clone();
    }
    old.key == row.key
}

impl D5Display {
    pub fn fill_rows_of(mut self, shown: &Self) -> Self {
        fill(&shown.brightness, &mut self.brightness, same_setting);
        fill(&shown.switches, &mut self.switches, same_setting);
        fill(&shown.units, &mut self.units, same_setting);
        fill(&shown.pages, &mut self.pages, same_setting);
        fill(&shown.charts, &mut self.charts, |old, row| {
            same_setting(&old.page, &mut row.page)
                && same_setting(&old.source, &mut row.source)
                && same_setting(&old.interval, &mut row.interval)
        });
        self
    }
}

impl FlowSetup {
    pub fn fill_rows_of(mut self, shown: &Self) -> Self {
        fill(&shown.fields, &mut self.fields, same_setting);
        fill(&shown.points, &mut self.points, |_, _| true);
        fill(&shown.alarms, &mut self.alarms, |old, row| {
            same_setting(&old.enabled, &mut row.enabled) && same_setting(&old.limit, &mut row.limit)
        });
        self
    }
}
