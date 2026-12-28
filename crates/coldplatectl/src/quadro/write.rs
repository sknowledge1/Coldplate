use std::error::Error;
use std::fmt::Write as _;

use coldplate_device::hidraw;
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_i18n::tr;
use coldplate_ipc::quadro::AquabusReview;
use coldplate_proto::quadro::{Difference, Settings, Status};

use super::{selected, shown};
use crate::saving::save_checked;
use crate::{CommandResult, aquabus_address_warning, aquaero_for_quadro_present, print};

pub(super) fn list_differences(differences: &[Difference]) -> String {
    let mut text = String::new();
    for difference in differences {
        let setting = difference.setting;
        let _ = writeln!(
            text,
            "{setting}: {} -> {}",
            shown(setting, difference.from),
            shown(setting, difference.to)
        );
    }
    text
}

pub(super) fn warn_if_aquaero_present() -> CommandResult {
    if !aquaero_for_quadro_present() {
        return Ok(());
    }
    // i18n: coldplatectl quadro restore, before writing; aquabus is the name of a connection between devices
    let text = tr(
        "Warning: an aquaero is connected too. A QUADRO connected to an aquaero by aquabus stores \
         what is written, but does not act on it.",
    );
    print(&format!("{text}\n"))
}

fn unchanged(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    written: &Settings,
) -> CommandResult {
    if selected(Some(&found.serial))? != *found
        || !device.still_connected(status)?
        || device.read_settings()? != *written
    {
        return Err(tr("The QUADRO, its profile or its settings changed.").into());
    }
    Ok(())
}

pub(super) fn address_warning(review: AquabusReview) -> String {
    format!(
        "aquabus.address: {} -> {}\n{}{}\n",
        review.from,
        review.to,
        aquabus_address_warning(&review.from, &review.to),
        tr(
            "Check that the address is free on this bus. Changing it can interrupt cooling control by an aquaero. Check the readings and outputs afterwards."
        )
    )
}

pub(crate) fn write_checked(
    device: &mut Quadro,
    found: &hidraw::Found,
    status: &Status,
    before: &Settings,
    after: &Settings,
    save: bool,
) -> CommandResult {
    unchanged(device, found, status, before)
        .map_err(|error| format!("{error}\n{}", tr("Nothing written. Read the device again.")))?;
    let advised = |error: Box<dyn Error>| -> Box<dyn Error> {
        if before.aquabus_address() == after.aquabus_address() || error.is::<crate::OutputClosed>()
        {
            return error;
        }
        let cooling = tr("Check cooling before retrying the address change.");
        format!("{error}\n{cooling}").into()
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the whole QUADRO settings report, after the device, profile and settings check; each caller of write_checked is marked"
    )]
    device.write_settings(after).map_err(|error| {
        let unsaved = tr("Coldplate could not confirm the settings write. No save was sent.");
        let again = tr("Read the QUADRO again before making another change.");
        advised(format!("{error}\n{unsaved} {again}").into())
    })?;
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_checked(
        SAVE_DELAY,
        told,
        device,
        |device| unchanged(device, found, status, after),
        |device| {
            #[expect(
                clippy::disallowed_methods,
                reason = "the delayed QUADRO save, between two checks of device, profile and the report just written"
            )]
            device.save()?;
            Ok(())
        },
    )
    .map_err(advised)
}
