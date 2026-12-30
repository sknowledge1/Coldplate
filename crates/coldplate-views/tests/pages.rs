use coldplate_views::{App, AppWindow, Octo, Page, PageInfo, Pages};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop};
use slint::{ComponentHandle, ModelRc};

const CHOOSE: &str = "Choose a page on the left.";
const NONE: &str = "There is no overview page. Add one with the plus next to “Overview Pages”.";

fn says(app: &AppWindow, text: &str) -> bool {
    ElementHandle::find_by_accessible_label(app, text).count() > 0
}

#[test]
fn a_window_without_overview_pages_says_how_to_add_one() {
    init_no_event_loop();
    let app = AppWindow::new().expect("the window");
    app.global::<App>().set_service_connected(true);
    app.global::<Octo>().set_connected(true);
    let page = PageInfo {
        name: "Loop".into(),
        unlocked: false,
    };

    for shown in [Page::Blank, Page::Overview] {
        app.global::<Pages>().set_pages(ModelRc::default());
        app.global::<Pages>().set_current(-1);
        app.set_page(shown);
        assert!(says(&app, NONE), "{shown:?}");
        assert!(!says(&app, CHOOSE), "{shown:?}");

        app.global::<Pages>()
            .set_pages(ModelRc::from([page.clone()]));
        assert!(!says(&app, NONE), "{shown:?}");
    }

    app.set_page(Page::Blank);
    assert!(says(&app, CHOOSE));

    app.set_page(Page::QuickView);
    app.global::<Pages>().set_pages(ModelRc::default());
    assert!(!says(&app, NONE));
}
