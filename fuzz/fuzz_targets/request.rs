#![no_main]

use std::io::ErrorKind;

use coldplate_ipc::graph::{Graph, Runner, World};
use coldplate_ipc::{Event, MOST_EVENT_LINE, MOST_REQUEST_LINE, Request, hex, read_message};
use coldplate_proto::octo;
use libfuzzer_sys::fuzz_target;

struct Still;

impl World for Still {
    fn value(&self, id: &str) -> Option<f64> {
        Some(id.len() as f64)
    }

    fn runs(&self, process: &str) -> bool {
        process.len().is_multiple_of(2)
    }

    fn stored(&self, block: u32) -> Option<f64> {
        Some(f64::from(block))
    }

    fn store(&mut self, _: u32, _: f64) {}
}

fn run(graph: &Graph) {
    if graph.problem().is_some() {
        return;
    }
    let _ = graph.sources().count();
    let mut runner = Runner::new(graph);
    for block in &graph.blocks {
        runner.test(graph, block.id);
    }
    for _ in 0..4 {
        let _ = runner.step(graph, &mut Still);
    }
}

fn handle(request: Request) {
    match request {
        Request::SetSettings { changes } => {
            for change in changes {
                if let Ok(setting) = change.name.parse::<octo::Setting>() {
                    let _ = setting.accepts(change.value);
                    let _ = setting.format(change.value);
                }
            }
        }
        Request::ApplyOcto { review, change } => {
            use coldplate_ipc::octo::{Change, touched};

            let settings = |text: &str| octo::Settings::from_report(&hex::decode(text)?).ok();
            let names = |text: &str| octo::Names::from_report(&hex::decode(text)?).ok();
            if let Change::Import {
                names: Some(report),
                ..
            } = &change
            {
                let _ = names(report);
            }
            match change {
                Change::Import {
                    settings: report, ..
                }
                | Change::Restore {
                    settings: report, ..
                } => {
                    if let (Some(before), Some(after)) =
                        (settings(&review.settings), settings(&report))
                    {
                        let _ = touched(&before, &after);
                        let _ = after.refused_changes(&before);
                    }
                }
                Change::Rename { changes } => {
                    if let Some(mut current) = names(&review.names) {
                        for (slot, name) in changes {
                            if let Ok(slot) = slot.parse() {
                                let _ = current.set(slot, &name);
                            }
                        }
                    }
                }
                Change::RetrySave => {}
            }
        }
        Request::WriteSettings { report } => {
            if let Some(bytes) = hex::decode(&report)
                && let Ok(settings) = octo::Settings::from_report(&bytes)
            {
                let _ = settings.refused_changes(&settings);
            }
        }
        Request::AquastreamXtSettings {
            edit: Some(edit), ..
        } => {
            let _ = edit.read();
            if let coldplate_ipc::aquastream_xt::Edit::FanPower { percent, .. } = edit {
                let _ = coldplate_proto::aquastream_xt::fan_power_byte(percent);
            }
        }
        Request::SetName { slot, .. } => {
            let _ = slot.parse::<octo::NameSlot>();
        }
        Request::SetVirtualSensors { sensors } => {
            for sensor in &sensors {
                let _ = sensor.host_id();
                run(&sensor.graph);
            }
        }
        Request::SetActions { actions } => {
            for action in &actions {
                run(&action.graph);
            }
        }
        _ => {}
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(command) = serde_json::from_slice::<coldplate_ipc::assistant::Command>(data) {
        let _ = command.seen();
    }
    let mut reader = data;
    loop {
        match read_message::<Request>(&mut reader, MOST_REQUEST_LINE) {
            Ok(Some(request)) => handle(request),
            Ok(None) => break,
            Err(error) if error.kind() == ErrorKind::InvalidData => {}
            Err(_) => break,
        }
    }
    let mut reader = data;
    loop {
        match read_message::<Event>(&mut reader, MOST_EVENT_LINE) {
            Ok(Some(event)) => drop(format!("{event:?}")),
            Ok(None) => break,
            Err(error) if error.kind() == ErrorKind::InvalidData => {}
            Err(_) => break,
        }
    }
});
