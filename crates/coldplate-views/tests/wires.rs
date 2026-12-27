use std::cell::RefCell;
use std::rc::Rc;

use coldplate_views::{AppWindow, BlockRow, ItemRow, Page, Play, PortRow};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop};
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, LogicalPosition, LogicalSize, ModelRc};

const MOST_INPUTS: usize = 4;
const WIDTH: f32 = 180.0;
const DOT_TOP: f32 = 3.0;
const DOT: f32 = 14.0;

fn input(block: usize, port: usize) -> String {
    format!("Input {block}.{port}")
}

fn block(id: usize, x: f32, inputs: usize, has_output: bool) -> BlockRow {
    let ports: Vec<PortRow> = (0..inputs)
        .map(|port| PortRow {
            label: input(id, port).into(),
            value: "0".into(),
            wired: true,
        })
        .collect();
    let rows = u16::try_from(inputs.max(1)).expect("few inputs");
    BlockRow {
        id: i32::try_from(id).expect("few blocks"),
        x,
        y: 20.0 + 130.0 * f32::from(u16::try_from(id % 10).expect("few blocks")),
        w: WIDTH,
        h: 32.0 + 20.0 * f32::from(rows),
        name: format!("Block {id}").into(),
        ports: ModelRc::from(ports.as_slice()),
        has_output,
        ..BlockRow::default()
    }
}

fn labelled(app: &AppWindow, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(app, label).collect()
}

#[test]
fn a_dragged_wire_lands_on_the_input_under_the_pointer() {
    init_no_event_loop();
    let app = AppWindow::new().expect("the window");
    app.window().set_size(LogicalSize::new(1600.0, 1000.0));
    let play = app.global::<Play>();
    let sources: Vec<BlockRow> = (0..=MOST_INPUTS)
        .map(|inputs| block(inputs, 40.0, inputs, true))
        .collect();
    let targets: Vec<BlockRow> = (1..=MOST_INPUTS)
        .map(|inputs| block(10 + inputs, 420.0, inputs, false))
        .collect();
    let blocks: Vec<BlockRow> = sources.iter().chain(&targets).cloned().collect();
    play.set_blocks(ModelRc::from(blocks.as_slice()));
    let items = [ItemRow::default()];
    play.set_sensors(ModelRc::from(items.as_slice()));
    play.set_actions(ModelRc::from(items.as_slice()));
    play.set_sensors_running(true);
    play.set_outputs_running(true);
    let dropped = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&dropped);
    play.on_wire_dropped(move |from, x, y| seen.borrow_mut().push((from, x, y)));
    app.show().expect("the window opens");

    for page in [Page::VirtualSensors, Page::OutputActions] {
        app.set_page(page);
        let outputs = labelled(&app, "Draw a Wire from Here");
        assert_eq!(outputs.len(), sources.len(), "{page:?}");
        let mut inputs = Vec::new();
        for target in &targets {
            let id = usize::try_from(target.id).expect("a block");
            for port in 0..id - 10 {
                let label = format!("Take the Wire off {}", input(id, port));
                let dots = labelled(&app, &label);
                assert_eq!(dots.len(), 1, "{page:?}: {label}");
                let corner = dots[0].absolute_position();
                let pointer = LogicalPosition::new(corner.x + DOT / 2.0, corner.y + DOT / 2.0);
                let row = f32::from(u16::try_from(port).expect("few inputs"));
                let place = (target.x, target.y + 26.0 + 20.0 * row + DOT_TOP + DOT / 2.0);
                inputs.push((input(id, port), pointer, place));
            }
        }
        for (source, output) in sources.iter().zip(&outputs) {
            for (name, pointer, place) in &inputs {
                let what = format!("{page:?}: block {} to {name}", source.id);
                output.mock_drag(*pointer, PointerEventButton::Left);
                let landed: Vec<_> = dropped.borrow_mut().drain(..).collect();
                let [(from, x, y)] = landed.as_slice() else {
                    panic!("{what}: landed {} times", landed.len());
                };
                assert_eq!(*from, source.id, "{what}");
                assert!(
                    (x - place.0).abs() < 0.5 && (y - place.1).abs() < 0.5,
                    "{what}: landed at {x}, {y} instead of {place:?}"
                );
            }
        }
    }
}
