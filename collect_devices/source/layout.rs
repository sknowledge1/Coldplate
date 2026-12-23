#[cfg(not(windows))]
use coldplate_proto::hid_descriptor::{ReportKind, applications, report_len};
use coldplate_proto::{aquaero, d5next, farbwerk360, highflow, leakshield, octo, quadro, versions};

use crate::{Device, Interface, Values};

impl Interface {
    #[cfg(not(windows))]
    pub fn describe(number: Option<u8>, descriptor: &[u8]) -> Self {
        let (apps, incomplete) = applications(descriptor);
        let kind = if incomplete.is_some() || apps.is_empty() {
            "unknown"
        } else if apps.iter().all(|&(page, _)| page >= 0xff00) {
            "vendor"
        } else {
            "excluded"
        };
        let mut info = Self {
            number,
            kind,
            ..Default::default()
        };
        for (name, kind) in [
            ("input", ReportKind::Input),
            ("feature", ReportKind::Feature),
            ("output", ReportKind::Output),
        ] {
            for id in 1..=255 {
                if let Some(len @ 1..=65535) = report_len(descriptor, kind, id) {
                    if info.descriptor.len() >= 32 {
                        info.kind = "unknown";
                        return info;
                    }
                    info.descriptor.insert(format!("{name}_{id:02x}"), len);
                }
            }
        }
        info
    }

    pub fn status_size(&self, product: u16) -> Option<usize> {
        if self.kind != "vendor" {
            return None;
        }
        let size = *self.descriptor.get("input_01")?;
        match (product, self.number, size) {
            (octo::USB_PRODUCT_ID, Some(1), octo::STATUS_REPORT_LEN)
            | (quadro::USB_PRODUCT_ID, Some(1), 188 | 220)
            | (aquaero::USB_PRODUCT_ID, Some(aquaero::USB_INTERFACE), 871 | 903)
            | (d5next::USB_PRODUCT_ID, _, 118 | 158)
            | (d5next::USB_PRODUCT_ID, Some(1), 162)
            | (highflow::USB_PRODUCT_ID, _, highflow::STATUS_REPORT_LEN)
            | (farbwerk360::USB_PRODUCT_ID, _, farbwerk360::STATUS_REPORT_LEN)
            | (leakshield::USB_PRODUCT_ID, _, 820)
            | (leakshield::USB_PRODUCT_ID, Some(1), 837) => Some(size),
            _ => None,
        }
    }
}

pub fn request(product: u16) -> Option<(u8, usize)> {
    match product {
        octo::USB_PRODUCT_ID => Some((3, octo::SETTINGS_REPORT_LEN)),
        quadro::USB_PRODUCT_ID => Some((3, quadro::SETTINGS_REPORT_LEN)),
        aquaero::USB_PRODUCT_ID => {
            Some((aquaero::SETTINGS_REPORT_ID, aquaero::SETTINGS_REPORT_LEN))
        }
        d5next::USB_PRODUCT_ID => Some((3, d5next::SETTINGS_REPORT_LEN)),
        highflow::USB_PRODUCT_ID => Some((3, highflow::SETTINGS_REPORT_LEN)),
        _ => None,
    }
}

pub fn decode(device: &mut Device, bytes: &[u8]) -> Option<Values> {
    let mut v = Values::new();
    let mut check = |fw: u16, known: bool| {
        if device.firmware.is_some_and(|prev| prev != fw) {
            return None;
        }
        device.firmware = Some(fw);
        known.then_some(())
    };
    match device.product_id {
        octo::USB_PRODUCT_ID => {
            let s = octo::Status::parse(bytes).ok()?;
            check(s.firmware, versions::OCTO.knows(s.firmware))?;
            v.insert("hardware", vec![Some(s.hardware.into())]);
            v.insert("flow_dl_h", vec![Some(s.flow_decilitres_per_hour.into())]);
            v.insert(
                "temperature_centi_c",
                s.temperatures.map(|t| t.map(|x| x.0.into())).into(),
            );
            v.insert("rpm", s.fans.map(|f| Some(f.rpm.into())).into());
            v.insert(
                "controller_centipercent",
                s.fans
                    .map(|f| Some(f.controller_centipercent.into()))
                    .into(),
            );
            v.insert("alarms", vec![Some(s.alarms_now.0.into())]);
        }
        quadro::USB_PRODUCT_ID => {
            let s = quadro::Status::parse(bytes).ok()?;
            check(
                s.firmware,
                matches!((bytes.len(), s.firmware), (188, 1028) | (220, 1032..=1034)),
            )?;
            v.insert("flow_dl_h", vec![Some(s.flow_decilitres_per_hour.into())]);
            v.insert(
                "temperature_centi_c",
                s.temperatures.map(|t| t.map(|x| x.0.into())).into(),
            );
            v.insert("rpm", s.fans.map(|f| Some(f.rpm.into())).into());
            v.insert(
                "controller_centipercent",
                s.fans
                    .map(|f| f.controller_centipercent.map(Into::into))
                    .into(),
            );
        }
        highflow::USB_PRODUCT_ID => {
            let s = highflow::Status::parse(bytes).ok()?;
            check(s.firmware, versions::HIGH_FLOW_NEXT.knows(s.firmware))?;
            v.insert(
                "flow_dl_h",
                vec![
                    s.flow_decilitres_per_hour.map(Into::into),
                    s.second_flow_decilitres_per_hour.map(Into::into),
                ],
            );
            v.insert(
                "temperature_centi_c",
                [s.internal, s.external]
                    .map(|t| t.map(|x| x.0.into()))
                    .into(),
            );
            v.insert("power_w", vec![Some(s.power_watts.into())]);
            v.insert("alarms", vec![Some(s.alarms.0.into())]);
        }
        d5next::USB_PRODUCT_ID => {
            let s = d5next::Status::parse(bytes).ok()?;
            check(s.firmware, versions::D5_NEXT.knows(s.firmware))?;
            v.insert(
                "temperature_centi_c",
                vec![s.coolant_centidegrees.map(Into::into)],
            );
            v.insert(
                "flow_dl_h",
                vec![s.flow_decilitres_per_hour.map(Into::into)],
            );
            v.insert("rpm", vec![Some(s.pump.rpm.into()), Some(s.fan.rpm.into())]);
        }
        aquaero::USB_PRODUCT_ID => {
            let status = aquaero::Status::from_report(bytes).ok()?;
            status.writable_model().ok()?;
            check(
                status.firmware,
                matches!((bytes.len(), status.firmware), (871, 2009) | (903, 2104)),
            )?;
            let s = aquaero::Readings::from_report(bytes).ok()?;
            v.insert("hardware", vec![Some(status.hardware.into())]);
            v.insert("rpm", s.fans.map(|f| f.map(|x| x.rpm.into())).into());
            v.insert("flow_dl_h", s.flows.map(|f| f.map(Into::into)).into());
            v.insert(
                "temperature_centi_c",
                s.temperatures.map(|t| t.map(Into::into)).into(),
            );
        }
        farbwerk360::USB_PRODUCT_ID => {
            let s = farbwerk360::Status::parse(bytes).ok()?;
            check(s.firmware, versions::FARBWERK_360.knows(s.firmware))?;
            v.insert(
                "temperature_centi_c",
                s.temperatures.map(|t| t.map(|x| x.0.into())).into(),
            );
        }
        leakshield::USB_PRODUCT_ID => {
            let s = leakshield::Status::parse(bytes).ok()?;
            check(s.firmware, s.firmware >= versions::FIRST_RUNNING)?;
            v.insert(
                "pressure_decimbar",
                vec![Some(s.pressure_decimillibar.into())],
            );
            v.insert(
                "temperature_centi_c",
                s.temperatures_centidegrees
                    .map(|t| t.map(Into::into))
                    .into(),
            );
            v.insert(
                "flow_dl_h",
                vec![s.flow_decilitres_per_hour.map(Into::into)],
            );
        }
        _ => return None,
    }
    Some(v)
}

pub fn settings(product: u16, bytes: &[u8]) -> Option<Values> {
    let mut v = Values::new();
    match product {
        octo::USB_PRODUCT_ID => {
            use octo::{Fan, Setting::*};
            let s = octo::Settings::from_report(bytes).ok()?;
            v.insert("pulses_per_litre", vec![Some(s.get(FlowPulsesPerLitre))]);
            v.insert("flow_correction", vec![Some(s.get(FlowCorrection))]);
            v.insert("signal_output", vec![Some(s.get(SignalOutput))]);
            v.insert("modes", Fan::all().map(|f| Some(s.get(Mode(f)))).collect());
            v.insert(
                "sources",
                Fan::all().map(|f| Some(s.get(Source(f)))).collect(),
            );
        }
        quadro::USB_PRODUCT_ID => {
            use quadro::{Fan, Setting::*};
            let s = quadro::Settings::from_report(bytes).ok()?;
            v.insert("pulses_per_litre", vec![Some(s.get(FlowPulsesPerLitre))]);
            v.insert("flow_correction", vec![Some(s.get(FlowCorrection))]);
            v.insert("aquabus_address", vec![Some(s.aquabus_address().into())]);
            v.insert("modes", Fan::all().map(|f| Some(s.get(Mode(f)))).collect());
            v.insert(
                "sources",
                Fan::all().map(|f| Some(s.get(Source(f)))).collect(),
            );
        }
        highflow::USB_PRODUCT_ID => {
            use highflow::Setting::*;
            let s = highflow::Settings::from_report(bytes).ok()?;
            for (name, key) in [
                ("signal_output", SignalOutput),
                ("aquabus_address", AquabusAddress),
                ("idle_brightness", IdleBrightness),
                ("standby_display_off", StandbyDisplayOff),
                ("standby_usb_suspend", StandbyOnUsbSuspend),
                ("standby_usb_disconnected", StandbyWhenUsbDisconnected),
                ("standby_no_aquabus", StandbyWithoutAquabus),
            ] {
                v.insert(name, vec![Some(s.get(key))]);
            }
            v.insert(
                "offset_centi_c",
                vec![Some(s.get(InternalOffset)), Some(s.get(ExternalOffset))],
            );
            v.insert(
                "alarm_limits",
                highflow::Alarm::ALL
                    .map(|a| Some(s.get(AlarmLimit(a))))
                    .into(),
            );
        }
        d5next::USB_PRODUCT_ID => {
            let s = d5next::Settings::from_report(bytes).ok()?;
            v.insert(
                "offset_centi_c",
                vec![Some(s.coolant_correction_centidegrees().into())],
            );
            v.insert(
                "alarm_limits",
                vec![Some(s.alarm_coolant_limit_centidegrees().into())],
            );
            v.insert(
                "chart_max_rpm",
                d5next::Channel::ALL
                    .map(|c| Some(s.setup(c).chart_maximum_rpm.into()))
                    .into(),
            );
        }
        aquaero::USB_PRODUCT_ID => {
            let s = aquaero::Settings::from_report(bytes).ok()?;
            v.insert(
                "modes",
                (0..aquaero::OUTPUT_COUNT)
                    .map(|i| s.mode_byte(i).map(Into::into))
                    .collect(),
            );
        }
        _ => return None,
    }
    Some(v)
}
