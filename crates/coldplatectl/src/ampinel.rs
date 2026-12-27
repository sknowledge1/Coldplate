use std::fmt::Write as _;

use coldplate_device::ampinel::Ampinel;
use coldplate_i18n::{tr, trf};

use crate::readings::temperature;
use crate::{CommandResult, STATUS_TIMEOUT, print};

pub fn status(serial: Option<&str>) -> CommandResult {
    let device = Ampinel::open(serial, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status(STATUS_TIMEOUT)?;
    // i18n: {0} is the device file of an AMPINEL power monitor
    let mut text = trf("AMPINEL on {0}", &[&device.path().display()]);
    text.push('\n');
    let hotspot = temperature(status.hotspot_centidegrees);
    writeln!(
        text,
        "{}: {:.1} W",
        tr("Total power"),
        f64::from(status.deciwatts) / 10.0
    )?;
    writeln!(
        text,
        "{}: {:.2} A",
        tr("Total current"),
        f64::from(status.centiamperes) / 100.0
    )?;
    writeln!(text, "{}: {} mV", tr("Input voltage"), status.millivolts)?;
    writeln!(text, "{}: {hotspot}", tr("Hotspot temperature"))?;
    for (i, current) in status.channel_milliamperes.iter().enumerate() {
        writeln!(
            text,
            "{}: {current} mA",
            // i18n: {0} is the channel number reported by the AMPINEL
            trf("Channel {0} current", &[&(i + 1)])
        )?;
    }
    writeln!(
        text,
        "{}",
        tr(
            "Channel numbers follow the AMPINEL report. Their positions on the connector are unknown."
        )
    )?;
    print(&text)
}
