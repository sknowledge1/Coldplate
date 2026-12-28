use slint::{Model, ModelRc, VecModel};

slint::include_modules!();

fn fill<T: Clone + PartialEq + 'static>(shown: &ModelRc<T>, now: &mut ModelRc<T>) {
    let Some(rows) = shown.as_any().downcast_ref::<VecModel<T>>() else {
        return;
    };
    if rows.row_count() != now.row_count() {
        return;
    }
    for (place, row) in now.iter().enumerate() {
        if rows.row_data(place).as_ref() != Some(&row) {
            rows.set_row_data(place, row);
        }
    }
    *now = shown.clone();
}

impl D5Display {
    pub fn fill_rows_of(mut self, shown: &Self) -> Self {
        fill(&shown.brightness, &mut self.brightness);
        fill(&shown.switches, &mut self.switches);
        fill(&shown.units, &mut self.units);
        fill(&shown.pages, &mut self.pages);
        fill(&shown.charts, &mut self.charts);
        self
    }
}
