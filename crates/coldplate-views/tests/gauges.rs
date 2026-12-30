use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use coldplate_views::{App, AppWindow, Octo, Page, PageElement, PageInfo, Pages, RingFace};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop, mock_elapsed_time};
use slint::{ComponentHandle, LogicalSize, Model, ModelRc, SharedString, VecModel};

const LOW: f32 = 10.0;
const HIGH: f32 = 50.0;

fn gauge(source: &str, reading: Option<f32>) -> PageElement {
    PageElement {
        x: 10.0,
        y: 10.0,
        w: 220.0,
        h: 220.0,
        opacity: 1.0,
        title: "Water".into(),
        thickness: 16.0,
        start: 120.0,
        sweep: 300.0,
        missing: reading.is_none(),
        fraction: reading.map_or(0.0, |reading| (reading - LOW) / (HIGH - LOW)),
        ring: RingFace {
            reading_of: reading.map_or("", |_| source).into(),
            animate: true,
            glide: 3800,
            ..RingFace::default()
        },
        ..PageElement::default()
    }
}

struct Watched {
    app: AppWindow,
    rows: Rc<VecModel<PageElement>>,
    asked: Rc<Cell<usize>>,
}

impl Watched {
    fn new() -> Self {
        init_no_event_loop();
        let app = AppWindow::new().expect("the window");
        app.window().set_size(LogicalSize::new(1280.0, 800.0));
        app.global::<App>().set_service_connected(true);
        app.global::<Octo>().set_connected(true);
        let pages = app.global::<Pages>();
        pages.set_pages(ModelRc::from([PageInfo {
            name: "Loop".into(),
            unlocked: false,
        }]));
        pages.set_current(0);
        let rows = Rc::new(VecModel::default());
        pages.set_elements(ModelRc::from(rows.clone()));
        let asked = Rc::new(Cell::new(0));
        let count = Rc::clone(&asked);
        pages.on_glide_share(move |_, _, _| {
            count.set(count.get() + 1);
            0.0
        });
        app.set_page(Page::Overview);
        Self { app, rows, asked }
    }

    fn settle(&self) {
        let found = ElementHandle::find_by_accessible_label(&self.app, "Water").count()
            + ElementHandle::find_by_accessible_label(&self.app, "Loop").count();
        assert!(found > 0);
        mock_elapsed_time(Duration::from_millis(100));
    }

    fn last_step_moves_slowly(&self, steps: &[PageElement]) -> bool {
        self.rows.set_vec(vec![steps[0].clone()]);
        self.settle();
        for step in &steps[1..] {
            self.rows.set_row_data(0, step.clone());
            self.settle();
        }
        let pages = self.app.global::<Pages>();
        pages.set_glide_beats(pages.get_glide_beats() + 1);
        self.asked.set(0);
        let mut nudged = self.rows.row_data(0).expect("the gauge");
        nudged.fraction += 0.001;
        self.rows.set_row_data(0, nudged);
        self.settle();
        let slow = self.asked.get() > 0;
        self.rows.set_vec(Vec::new());
        self.settle();
        slow
    }
}

#[test]
fn a_gauge_moves_slowly_only_between_two_readings_of_the_same_source() {
    let watched = Watched::new();
    let water = |reading| gauge("0 water 10 50", reading);
    let slow = |steps: &[PageElement]| watched.last_step_moves_slowly(steps);

    assert!(slow(&[water(Some(20.0)), water(Some(40.0))]));
    assert!(slow(&[water(None), water(Some(10.0)), water(Some(40.0))]));
    let mut renamed = water(Some(40.0));
    renamed.unit = "°C".into();
    assert!(slow(&[water(Some(20.0)), renamed]));

    assert!(!slow(&[water(None), water(Some(40.0))]));
    assert!(!slow(&[water(Some(40.0)), water(None)]));
    assert!(!slow(&[water(Some(10.0)), water(None), water(Some(40.0))]));
    assert!(!slow(&[
        water(Some(20.0)),
        gauge("0 fan 10 50", Some(40.0))
    ]));
    assert!(!slow(&[
        water(Some(20.0)),
        gauge("0 water 0 50", Some(40.0))
    ]));
    let mut still = water(Some(40.0));
    still.ring.animate = false;
    assert!(!slow(&[water(Some(20.0)), still.clone()]));
    assert!(!slow(&[
        water(Some(20.0)),
        water(Some(40.0)),
        still,
        water(Some(40.0))
    ]));
    let other_page = gauge("1 water 10 50", Some(40.0));
    assert!(!slow(&[water(Some(20.0)), other_page.clone()]));
    assert!(!slow(&[water(Some(20.0)), water(Some(40.0)), other_page]));
    let own_number = |number| {
        let mut own = water(Some(number));
        own.ring.reading_of = SharedString::new();
        own
    };
    assert!(!slow(&[own_number(20.0), own_number(40.0)]));
}
