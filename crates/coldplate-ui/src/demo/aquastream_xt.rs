use coldplate_ipc::aquastream_xt::Edit;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::{Event, hex};
use coldplate_proto::aquastream_xt::{Settings, fan_power_byte, undo_target};

const SETTINGS: [u8; 52] = [
    0x06, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x08, 0x08, 0x10, 0x27, 0x70, 0x05, 0x03, 0x00, 0x13, 0x04,
    0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0x94, 0x11, 0x28, 0x0f, 0x01, 0xb3, 0x64, 0x00, 0x02, 0xac,
    0x0d, 0x64, 0x00, 0x64, 0x00, 0x64, 0x00, 0x60, 0x09, 0x04, 0x10, 0x4c, 0xff, 0x00, 0x00, 0x83,
    0x32, 0x4c, 0x1d, 0x00,
];

pub(super) struct Pump {
    held: Settings,
    pair: Vec<u8>,
    read: Option<u32>,
}

impl Pump {
    pub fn new() -> Self {
        Self {
            held: Settings::parse(&SETTINGS).expect("the demo report has a known length"),
            pair: Vec::new(),
            read: None,
        }
    }

    fn undo(&self) -> Option<Settings> {
        undo_target(&self.pair, &self.held)
    }

    fn change(&mut self, edit: Edit) -> Result<(), String> {
        if self.read.take() != Some(edit.read()) {
            return Err(tr(
                "The aquastream XT changed or reconnected after the review. Read it again and review the change.",
            ));
        }
        let current = &self.held;
        let after = match edit {
            Edit::FanPower { percent, .. } => fan_power_byte(percent)
                .and_then(|byte| current.with_fan_power(byte))
                .map_err(|error| error.to_string())?,
            Edit::Undo { .. } => self.undo().ok_or_else(|| {
                tr(
                    "Coldplate has no earlier fan power to restore. The pump changed after the last change, or none was saved.",
                )
            })?,
        };
        self.pair = [current.report(), after.report()].concat();
        self.held = after;
        Ok(())
    }

    pub fn answer(
        &mut self,
        serial: String,
        query: u32,
        edit: Option<Edit>,
        demo: &str,
    ) -> Vec<Event> {
        let result = if serial != demo {
            Err(tr("No matching aquastream XT is connected."))
        } else if let Some(edit) = edit {
            self.change(edit)
        } else {
            Ok(())
        };
        let report = result.map(|()| {
            self.read = Some(query);
            hex::encode(self.held.report())
        });
        let undo = report
            .is_ok()
            .then(|| self.undo().map(|before| before.fan_power_byte()))
            .flatten();
        vec![
            Event::Done,
            Event::AquastreamXtSettings {
                serial,
                query,
                undo,
                report,
            },
        ]
    }
}
