#![no_main]

use coldplate_proto::checksum::{report_checksum_is_valid, seal_report};
use coldplate_proto::hid_descriptor::{self, ReportKind};
use coldplate_proto::{
    ampinel, aquaero, aquastream, aquastream_xt, d5next, farbwerk_usb, farbwerk360, highflow,
    highflow_usb, leakshield, octo, poweradjust3, quadro, versions,
};
use libfuzzer_sys::fuzz_target;

fn framed(body: &[u8], id: u8, len: usize) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    let taken = body.len().min(len - 1);
    report[1..=taken].copy_from_slice(&body[..taken]);
    seal_report(&mut report);
    report
}

fn with_id(body: &[u8], id: u8) -> Vec<u8> {
    let mut report = vec![id];
    report.extend_from_slice(body);
    report
}

fn chosen<T: Copy>(all: &[T], body: &[u8]) -> Vec<T> {
    body.iter()
        .rev()
        .take(8)
        .map(|&byte| all[usize::from(byte) * all.len() / 256])
        .collect()
}

fn octo_settings(settings: &octo::Settings, body: &[u8]) {
    let all = octo::Setting::all();
    for &setting in &all {
        let value = settings.get(setting);
        let _ = setting.format(value);
        let _ = setting.accepts(value);
    }
    let mut changed = settings.clone();
    for setting in chosen(&all, body) {
        let _ = changed.set(setting, settings.get(setting).wrapping_add(1));
    }
    for controller in octo::LedController::all() {
        let record = settings.led_record(controller);
        let _ = record.fields();
        let _ = record.known_effect();
        let _ = record.listed_colours();
        let _ = record.limit_count();
        let _ = record.to_bytes();
    }
    let _ = settings.checksum();
    let _ = settings.differences(&changed);
    let _ = settings.refused_changes(&changed);
    let _ = changed.refused_changes(settings);
    let _ = settings.unexplained_differences(&changed);
}

fn octo(body: &[u8]) {
    let _ = octo::Status::identity(&with_id(body, octo::STATUS_REPORT_ID));
    if let Ok(status) = octo::Status::parse(&with_id(body, octo::STATUS_REPORT_ID)) {
        let _ = octo::override_packet(&status.overrides());
        let _ = status.to_report();
        let _ = status.serial_text();
    }
    let report = framed(body, octo::SETTINGS_REPORT_ID, octo::SETTINGS_REPORT_LEN);
    if let Ok(settings) = octo::Settings::from_report(&report) {
        octo_settings(&settings, body);
    }
    let report = framed(body, octo::NAMES_REPORT_ID, octo::NAMES_REPORT_LEN);
    if let Ok(names) = octo::Names::from_report(&report) {
        for slot in octo::NameSlot::all() {
            let _ = names.get(slot);
        }
    }
    if let Some(record) = octo::LedRecord::parse(body) {
        let _ = record.fields();
        let _ = record.known_effect();
        let _ = record.listed_colours();
        let _ = record.limit_count();
        let _ = record.to_bytes();
    }
    if let Some(info) = octo::DeviceInfo::parse(body) {
        let _ = info.serial_text();
    }
}

fn quadro(body: &[u8]) {
    let _ = quadro::Status::parse(&with_id(body, quadro::STATUS_REPORT_ID));
    let report = framed(
        body,
        quadro::SETTINGS_REPORT_ID,
        quadro::SETTINGS_REPORT_LEN,
    );
    if let Ok(settings) = quadro::Settings::from_report(&report) {
        for led in quadro::LedController::all() {
            let record = settings.led(led);
            let _ = settings.with_single_colour(led, None);
            let _ = settings.with_single_colour(
                led,
                Some(quadro::SingleColour {
                    first_led: record.first_led,
                    led_count: record.led_count,
                    colour: record.colours[0],
                }),
            );
            let _ = settings.twin(led);
            let _ = settings.without_copy(led);
            for from in quadro::LedController::all() {
                let _ = settings.with_copy(led, from, record.first_led, record.led_count);
            }
        }
        let all = quadro::Setting::all();
        for &setting in &all {
            let value = settings.get(setting);
            let _ = setting.format(value);
            let _ = quadro::pump_risk(setting, value);
        }
        let mut changed = settings.clone();
        for setting in chosen(&all, body) {
            let _ = changed.set(setting, settings.get(setting).wrapping_add(1));
        }
        let _ = settings.differences(&changed);
        let _ = settings.unexplained_differences(&changed);
        let _ = settings.refused_changes(&changed);
        let _ = changed.refused_changes(&settings);
        let _ = settings.aquabus_address();
        changed.keep_aquabus_address(&settings);
    }
    let report = framed(body, quadro::NAMES_REPORT_ID, quadro::NAMES_REPORT_LEN);
    if let Ok(names) = quadro::Names::from_report(&report) {
        for slot in quadro::NameSlot::all() {
            let _ = names.get(slot);
        }
    }
}

fn highflow(body: &[u8]) {
    let status = highflow::Status::parse(&with_id(body, highflow::STATUS_REPORT_ID));
    if let Ok(status) = &status {
        let _ = status.power();
    }
    let report = framed(
        body,
        highflow::SETTINGS_REPORT_ID,
        highflow::SETTINGS_REPORT_LEN,
    );
    if let Ok(settings) = highflow::Settings::from_report(&report) {
        let all = highflow::Setting::all();
        for &setting in &all {
            let _ = setting.format(settings.get(setting));
        }
        let mut changed = settings.clone();
        for setting in chosen(&all, body) {
            let _ = changed.set(setting, settings.get(setting).wrapping_add(1));
        }
        let _ = settings.differences(&changed);
        let _ = settings.unexplained_differences(&changed);
        let _ = settings.problems();
        let _ = settings.new_problems(&changed);
        let _ = settings.risks(&changed);
        if let Ok(status) = &status {
            let _ = highflow::alarms_firing_at_once(&settings, &changed, status);
            let _ = highflow::alarms_firing_at_once(&changed, &settings, status);
        }
    }
    let report = framed(body, highflow::NAMES_REPORT_ID, highflow::NAMES_REPORT_LEN);
    if let Ok(names) = highflow::Names::from_report(&report) {
        for slot in highflow::NameSlot::all() {
            let _ = names.get(slot);
        }
    }
}

fn farbwerk360(body: &[u8]) {
    let _ = farbwerk360::Status::parse(&with_id(body, farbwerk360::STATUS_REPORT_ID));
    let report = framed(
        body,
        farbwerk360::SETTINGS_REPORT_ID,
        farbwerk360::SETTINGS_REPORT_LEN,
    );
    if let Ok(settings) = farbwerk360::Settings::from_report(&report) {
        let _ = settings.routes();
        for controller in farbwerk360::Controller::all() {
            let _ = settings.in_use(controller);
            let _ = coldplate_ipc::farbwerk::can_duplicate(&settings, controller);
            let _ = coldplate_ipc::farbwerk::can_remove(&settings, controller);
        }
        let all = farbwerk360::Setting::all();
        for &setting in &all {
            if let Some(value) = settings.get(setting) {
                let _ = setting.format(value);
            }
        }
        let mut changed = settings.clone();
        for setting in chosen(&all, body) {
            if let Some(value) = settings.get(setting) {
                let _ = changed.set(setting, value.wrapping_add(1));
            }
        }
        let _ = settings.differences(&changed);
        let _ = settings.unexplained_differences(&changed);
    }
}

fn d5next(body: &[u8]) {
    let status = with_id(body, d5next::STATUS_REPORT_ID);
    let _ = d5next::status_serial(&status);
    if let Ok(status) = d5next::Status::parse(&status)
        && let Some(word) = status.alarm_word
    {
        let _ = d5next::alarm_flags(word);
    }
    let report = framed(
        body,
        d5next::SETTINGS_REPORT_ID,
        d5next::SETTINGS_REPORT_LEN,
    );
    if let Ok(settings) = d5next::Settings::from_report(&report) {
        let _ = settings.with_offset(settings.coolant_correction_centidegrees());
        let _ = settings.check_fan();
        let copy = settings.with_lighting(
            settings.leds_enabled(),
            settings.led_effect(),
            settings.led_colour(),
        );
        assert_eq!(copy.as_ref(), Ok(&settings));
        let mut draft = settings.clone();
        for channel in d5next::Channel::ALL {
            let _ = settings.check_control(channel);
            let _ = settings.lowest_output(channel);
            for field in d5next::FanField::all(channel) {
                let _ = draft.set_control(channel, field, field.get_on(channel, &settings));
            }
        }
        for field in d5next::DisplayField::all() {
            if let Ok(copy) = draft.with_display(field, field.get(&settings)) {
                draft = copy;
            }
        }
        for field in d5next::AlarmField::ALL {
            if let Ok(copy) = draft.restoring_alarm(field, field.get(&settings)) {
                draft = copy;
            }
        }
        assert_eq!(draft, settings);
        let _ = settings.shows_a_page();
        let limit = settings.alarm_coolant_limit_centidegrees();
        if let Ok(copy) = settings.restoring_alarm_limit(limit) {
            assert_eq!(copy, settings);
        }
        let _ = settings.with_alarm_limit(limit);
        for channel in d5next::Channel::ALL {
            let _ = settings.setup(channel);
            let _ = settings.control(channel).mode.to_string();
        }
    }
}

fn aquaero(body: &[u8]) {
    if let Ok(status) = aquaero::Status::from_report(&with_id(body, aquaero::STATUS_REPORT_ID)) {
        let _ = status.model();
        let _ = status.writable_model();
    }
    let _ = aquaero::Readings::from_report(&with_id(body, aquaero::STATUS_REPORT_ID));
    let mut temperatures = None;
    for len in aquaero::READINGS_STATUS_LENS {
        let mut status = framed(body, aquaero::STATUS_REPORT_ID, len);
        status[5..7].copy_from_slice(&aquaero::STRUCTURE_VERSION.to_be_bytes());
        temperatures = aquaero::Readings::from_report(&status)
            .ok()
            .map(|r| r.temperatures);
    }
    let mut report = framed(
        body,
        aquaero::SETTINGS_REPORT_ID,
        aquaero::SETTINGS_REPORT_LEN,
    );
    if let Ok(settings) = aquaero::Settings::from_report(&report) {
        if let Some(controls) = settings.controls() {
            let _ = aquaero::shared_controllers(&controls.outputs);
            let _ = controls.software_users();
        }
        for index in 0..=aquaero::OUTPUT_COUNT {
            let _ = settings.mode_byte(index);
            let _ = settings.mode(index);
            let _ = settings.flags(index);
            let _ = settings.regulates_speed(index);
            for model in [aquaero::Model::Aquaero5, aquaero::Model::Aquaero6] {
                for mode in [aquaero::OutputMode::Dc, aquaero::OutputMode::Pwm] {
                    let _ = settings.with_modes(&[(index, mode)], model);
                }
            }
        }
    }
    report[1..3].copy_from_slice(&aquaero::STRUCTURE_VERSION.to_be_bytes());
    if let Ok(settings) = aquaero::Settings::from_report(&report) {
        let status = coldplate_ipc::AquaeroStatus {
            hardware: 6000,
            firmware: 2104,
            structure: aquaero::STRUCTURE_VERSION,
        };
        if let Ok(mut snapshot) = coldplate_ipc::aquaero::Snapshot::read(status, &settings) {
            use coldplate_ipc::aquaero::{
                AssignmentChange, AssignmentEdit, ModeChange, ModeEdit, PointChange, PointEdit,
                PointField, PresetChange, PresetEdit, SharedAssignmentChange, SharedAssignmentEdit,
                SharedPointChange, SharedPointEdit, SharedPresetChange, SharedPresetEdit,
                SharedTargetChange, SharedTargetEdit, TargetChange, TargetEdit,
            };

            snapshot.writable = true;
            let change = AssignmentChange {
                output: report[3],
                from: u16::from_be_bytes([report[4], report[5]]),
                to: u16::from_be_bytes([report[6], report[7]]),
            };
            let _ = snapshot.apply_assignment(AssignmentEdit {
                review: 1,
                change,
                fan_only: true,
            });
            let _ = settings.with_fan_assignment(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.from,
                change.to,
            );
            let change = SharedAssignmentChange {
                output: change.output,
                from: change.from,
                to: change.to,
                from_outputs: std::array::from_fn(|i| report[8] & (1 << i) != 0),
                to_outputs: std::array::from_fn(|i| report[9] & (1 << i) != 0),
            };
            let _ = change.inverse();
            let _ = snapshot.apply_shared_assignment(SharedAssignmentEdit {
                review: 1,
                change,
                fans_only: true,
            });
            let _ = settings.with_shared_fan_assignment(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.from,
                change.to,
                change.from_outputs,
                change.to_outputs,
            );
            let change = PresetChange {
                output: report[3],
                preset: u16::from_be_bytes([report[4], report[5]]),
                hundredths: u16::from_be_bytes([report[6], report[7]]),
            };
            let _ = snapshot.check_preset(PresetEdit {
                review: 1,
                change,
                fan_only: true,
            });
            let _ = settings.with_fan_preset(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.preset,
                change.hundredths,
            );
            let shared = SharedPresetChange {
                outputs: std::array::from_fn(|i| report[3] & (1 << i) != 0),
                aquabus: std::array::from_fn(|i| report[2] & (1 << i) != 0),
                preset: change.preset,
                hundredths: change.hundredths,
            };
            let _ = snapshot.check_shared_preset(SharedPresetEdit {
                review: 1,
                change: shared,
                fans_only: true,
                slots_checked: report[1] & 1 != 0,
            });
            let _ = snapshot.apply_shared_preset(shared);
            let bus = aquaero::Group {
                outputs: shared.outputs,
                aquabus: shared.aquabus,
            };
            let _ = settings.with_group_preset(
                aquaero::Model::Aquaero6,
                bus,
                shared.preset,
                shared.hundredths,
            );
            snapshot.temperatures = temperatures;
            let change = TargetChange {
                output: report[3],
                pid: u16::from_be_bytes([report[4], report[5]]),
                hundredths: i16::from_be_bytes([report[6], report[7]]),
            };
            let _ = snapshot.check_target(TargetEdit {
                review: 1,
                change,
                fan_only: true,
            });
            let _ = settings.with_fan_target(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.pid,
                change.hundredths,
            );
            let group = SharedTargetChange {
                outputs: shared.outputs,
                aquabus: shared.aquabus,
                pid: change.pid,
                hundredths: change.hundredths,
            };
            let _ = snapshot.apply_shared_target(SharedTargetEdit {
                review: 1,
                change: group,
                fans_only: true,
                slots_checked: report[1] & 1 != 0,
            });
            let _ = settings.with_group_target(
                aquaero::Model::Aquaero6,
                bus,
                group.pid,
                group.hundredths,
            );
            let change = PointChange {
                output: report[3],
                curve: u16::from_be_bytes([report[4], report[5]]),
                point: u16::from_be_bytes([report[6], report[7]]),
                hundredths: u16::from_be_bytes([report[8], report[9]]),
            };
            let edit = PointEdit {
                review: 1,
                change,
                fan_only: true,
            };
            if let Some(controls) = settings.controls() {
                let curve = &controls.curves[usize::from(report[4] & 3)];
                let _ = curve.check_fan_point(change.point, change.hundredths);
                let _ = curve.check_fan_point_temperature(change.point, change.hundredths);
                let mut endpoint = aquaero::Curve {
                    source: 0,
                    start: Some((change.curve % 10_001) as i16),
                    points: std::array::from_fn(|i| aquaero::Point {
                        temperature: Some(2000 + i as i16 * 50),
                        power: i as u16 * 600,
                    }),
                };
                endpoint.points[14].temperature = Some(2700 + i16::from(report[3]));
                endpoint.points[15] = aquaero::Point {
                    temperature: Some(2700 + (change.point % 7302) as i16),
                    power: 10_000,
                };
                let _ = endpoint.check_fan_point_temperature(16, change.hundredths);
                endpoint.points[0].power = change.point % 601;
                let _ = endpoint.check_fan_point(1, change.hundredths);
            }
            let _ = snapshot.check_point(edit);
            let _ = snapshot.apply_point(edit);
            let _ = settings.with_fan_point(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.curve,
                change.point,
                change.hundredths,
            );
            let _ = snapshot.check_point_temperature(edit);
            let _ = snapshot.apply_point_temperature(edit);
            let _ = settings.with_fan_point_temperature(
                aquaero::Model::Aquaero6,
                usize::from(change.output).wrapping_sub(1),
                change.curve,
                change.point,
                change.hundredths,
            );
            let group = SharedPointChange {
                outputs: shared.outputs,
                aquabus: shared.aquabus,
                curve: change.curve,
                point: change.point,
                hundredths: change.hundredths,
            };
            for field in [PointField::Output, PointField::Temperature] {
                let _ = snapshot.apply_shared_point(
                    field,
                    SharedPointEdit {
                        review: 1,
                        change: group,
                        fans_only: true,
                        slots_checked: report[1] & 1 != 0,
                    },
                );
                let _ = snapshot.matches_shared_point(field, group, 0, Some(2500));
            }
            let _ = snapshot.shared_point_temperature_range(group.curve, group.point);
            for write in [
                aquaero::Settings::with_group_point,
                aquaero::Settings::with_group_point_temperature,
            ] {
                let _ = write(
                    &settings,
                    aquaero::Model::Aquaero6,
                    bus,
                    group.curve,
                    group.point,
                    group.hundredths,
                );
            }
            let _ = snapshot.check_mode(ModeEdit {
                review: 1,
                change: ModeChange {
                    output: report[3],
                    pwm: report[4] & 1 != 0,
                },
                fan_only: true,
            });
        }
    }
    let _ = aquaero::described_length(body);
    let _ = aquaero::check_commands(body);
    let _ = aquaero::check_writable(body);
}

fn descriptor(body: &[u8]) {
    let Some((&id, descriptor)) = body.split_first() else {
        return;
    };
    for kind in [ReportKind::Input, ReportKind::Output, ReportKind::Feature] {
        let _ = hid_descriptor::report_len(descriptor, kind, id);
    }
    let _ = hid_descriptor::applications(descriptor);
}

fuzz_target!(|data: &[u8]| {
    let Some((&which, body)) = data.split_first() else {
        return;
    };
    let _ = report_checksum_is_valid(body);
    let mut listening = versions::Listening::default();
    for at in [0, 0x0B, 0x0D, usize::from(which)] {
        let _ = listening.hear(versions::look(
            body,
            octo::STATUS_REPORT_ID,
            at,
            usize::from(which),
        ));
    }
    match which % 14 {
        0 => octo(body),
        1 => quadro(body),
        2 => highflow(body),
        3 => farbwerk360(body),
        4 => d5next(body),
        5 => {
            if let Ok(status) =
                leakshield::Status::parse(&with_id(body, leakshield::STATUS_REPORT_ID))
            {
                let _ = status.fill_centipercent();
            }
        }
        6 => aquaero(body),
        7 => descriptor(body),
        8 => {
            let _ = aquastream::Status::parse(body);
            let mut report = with_id(body, aquastream::STATUS_REPORT_ID);
            report.resize(aquastream::STATUS_REPORT_LEN, 0);
            if let Ok(status) = aquastream::Status::parse(&report) {
                let _ = status.serial_number();
            }
        }
        9 => {
            let _ = aquastream_xt::Status::parse(body, 12);
            let mut report = with_id(body, aquastream_xt::STATUS_REPORT_ID);
            report.resize(aquastream_xt::STATUS_REPORT_LEN, 0);
            let at = aquastream_xt::SERIAL_OFFSET;
            report[at..at + 2].copy_from_slice(&12u16.to_le_bytes());
            let _ = aquastream_xt::Status::parse(&report, 12);
            let _ = aquastream_xt::Settings::parse(body);
            let mut report = with_id(body, aquastream_xt::SETTINGS_REPORT_ID);
            report.resize(aquastream_xt::SETTINGS_REQUEST_LEN, 0);
            for len in aquastream_xt::SETTINGS_REPORT_LENS {
                if let Ok(settings) = aquastream_xt::Settings::parse(&report[..len]) {
                    let _ = settings.rows(false);
                    let _ = settings.rows(true);
                    let byte = body.last().copied().unwrap_or_default();
                    if let Ok(after) = settings.with_fan_power(byte) {
                        assert!(settings.only_fan_power_differs(&after));
                        let pair = [settings.report(), after.report()].concat();
                        assert_eq!(
                            aquastream_xt::undo_target(&pair, &after),
                            Some(settings.clone())
                        );
                    }
                    let _ = aquastream_xt::undo_target(body, &settings);
                }
            }
        }
        10 => {
            let _ = poweradjust3::Status::parse(body, 12);
            let mut report = with_id(body, poweradjust3::STATUS_REPORT_ID);
            report.resize(poweradjust3::STATUS_REPORT_LEN, 0);
            let at = poweradjust3::SERIAL_OFFSET;
            report[at..at + 2].copy_from_slice(&12u16.to_le_bytes());
            for len in poweradjust3::STATUS_REPORT_LENS {
                let _ = poweradjust3::Status::parse(&report[..len], 12);
            }
        }
        11 => {
            let _ = highflow_usb::Status::parse(body, 12);
            let mut report = with_id(body, highflow_usb::STATUS_REPORT_ID);
            report.resize(highflow_usb::STATUS_REPORT_LEN, 0);
            let at = highflow_usb::SERIAL_OFFSET;
            report[at..at + 2].copy_from_slice(&12u16.to_le_bytes());
            for len in highflow_usb::STATUS_REPORT_LENS {
                let _ = highflow_usb::Status::parse(&report[..len], 12);
            }
        }
        12 => {
            let _ = farbwerk_usb::Status::parse(body);
            let mut report = with_id(body, farbwerk_usb::STATUS_REPORT_ID);
            report.resize(farbwerk_usb::STATUS_REPORT_LENS[1], 0);
            report[1..3].copy_from_slice(&farbwerk_usb::STRUCTURE.to_be_bytes());
            for len in farbwerk_usb::STATUS_REPORT_LENS {
                if let Ok(status) = farbwerk_usb::Status::parse(&report[..len]) {
                    let _ = status.serial_number();
                }
            }
        }
        _ => {
            let _ = ampinel::status_descriptor(body);
            let _ = ampinel::Status::parse(body);
            let mut report = with_id(body, ampinel::STATUS_REPORT_ID);
            report.resize(ampinel::STATUS_REPORT_LEN, 0);
            if let Ok(status) = ampinel::Status::parse(&report) {
                let _ = status.serial_number();
            }
        }
    }
});
