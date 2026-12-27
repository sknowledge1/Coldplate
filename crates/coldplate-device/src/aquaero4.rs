use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use coldplate_proto::aquaero4::{Command, OUTPUT_REPORT_LEN, Output};

use crate::hidraw::Hidraw;

pub struct Aquaero4 {
    hid: Hidraw,
}

impl Aquaero4 {
    pub fn open_for_service(path: &Path, write: bool) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_for_service(path, write)?,
        })
    }

    pub fn next_report(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        self.hid.read_input_report(timeout)
    }

    pub fn drop_waiting_reports(&mut self) -> io::Result<()> {
        let until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until && self.next_report(Duration::ZERO)?.is_some() {}
        Ok(())
    }

    pub fn send(
        &mut self,
        output: &Output,
        check: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        let report = numbered(output)?;
        self.hid.write_checked_output_report(&report, check)
    }
}

fn numbered(output: &Output) -> io::Result<[u8; 1 + OUTPUT_REPORT_LEN]> {
    let report = output.as_report();
    Command::try_from(report[0])
        .map_err(|refused| io::Error::new(io::ErrorKind::InvalidInput, refused))?;
    let mut numbered = [0; 1 + OUTPUT_REPORT_LEN];
    numbered[1..].copy_from_slice(report);
    Ok(numbered)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use coldplate_proto::aquaero4::{NamedSensor, StatusReport, made_up, stored_name};

    use super::*;

    #[test]
    fn a_change_goes_out_once_behind_a_zero_report_number_and_not_after_a_failed_check() {
        let path = std::env::temp_dir().join(format!("coldplate-aquaero4-{}", std::process::id()));
        fs::write(&path, []).unwrap();
        let status = StatusReport::parse(&made_up(12345 << 16 | 1)).unwrap();
        let name = stored_name("Case").unwrap();
        let sensor = NamedSensor::new(0).unwrap();
        let output = Output::new(Command::Use, &status, &[(sensor, name)]).unwrap();
        let mut device = Aquaero4::open_for_service(&path, true).unwrap();
        let refused = device.send(&output, &mut || Err(io::Error::other("asleep")));
        assert_eq!(refused.unwrap_err().to_string(), "asleep");
        assert!(fs::read(&path).unwrap().is_empty());
        device.send(&output, &mut || Ok(())).unwrap();
        let sent = fs::read(&path).unwrap();
        assert_eq!((sent.len(), sent[0], sent[1]), (377, 0, 103));
        assert_eq!(sent[2..], *output.settings().as_bytes());
        fs::remove_file(&path).unwrap();
    }
}
