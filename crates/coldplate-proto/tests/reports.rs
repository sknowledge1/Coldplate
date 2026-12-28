use coldplate_proto::checksum::seal_report;
use coldplate_proto::report::ReportError::{self, *};
use coldplate_proto::{
    ampinel, aquastream, aquastream_xt, d5next, farbwerk_usb, farbwerk360, highflow, highflow_usb,
    leakshield, octo, poweradjust3, quadro,
};

#[track_caller]
fn sealed<T>(
    read: fn(&[u8]) -> Result<T, ReportError>,
    id: u8,
    length: usize,
    structure: Option<u16>,
) {
    let refused = |id, length, structure: u16, damage| {
        let mut report = vec![0; length];
        report[0] = id;
        report[1..3].copy_from_slice(&structure.to_be_bytes());
        seal_report(&mut report);
        report[length / 2] ^= damage;
        read(&report).err()
    };
    let version = structure.unwrap_or(0);
    assert_eq!(refused(id, length, version, 0), None);
    let (other, newer) = (id ^ 8, version + 1);
    for found in [length - 1, length + 1] {
        let reason = refused(other, found, newer, 1);
        assert!(matches!(reason, Some(WrongLength { found: f, .. }) if f == found));
    }
    let wrong_id = WrongReportId {
        expected: id,
        found: other,
    };
    assert_eq!(refused(other, length, newer, 1), Some(wrong_id));
    assert_eq!(refused(id, length, newer, 1), Some(WrongChecksum { id }));
    let unknown = structure.map(|expected| UnknownStructure {
        expected,
        found: newer,
    });
    assert_eq!(refused(id, length, newer, 0), unknown);
}

#[track_caller]
fn unsealed<T, E>(
    read: impl Fn(&[u8]) -> Result<T, E>,
    id: u8,
    lengths: &[usize],
    or_longer: bool,
    (at, value): (usize, [u8; 2]),
) {
    for length in 0..700 {
        let mut report = vec![0; length];
        if let Some(field) = report.get_mut(at..at + 2) {
            field.copy_from_slice(&value);
        }
        let known = lengths.contains(&length) || or_longer && length > lengths[0];
        for first in [id, id ^ 8] {
            if let Some(byte) = report.first_mut() {
                *byte = first;
            }
            let taken = read(&report).is_ok();
            assert_eq!(taken, known && first == id, "{length} bytes, ID {first}");
        }
    }
}

#[test]
fn a_report_is_refused_for_its_length_then_id_checksum_and_structure() {
    sealed(octo::Settings::from_report, 3, 1631, Some(2));
    sealed(octo::Names::from_report, 8, 1013, None);
    sealed(quadro::Settings::from_report, 3, 961, Some(3));
    sealed(quadro::Names::from_report, 8, 1013, Some(3));
    sealed(highflow::Settings::from_report, 3, 682, Some(1));
    sealed(highflow::Names::from_report, 8, 773, None);
    sealed(farbwerk360::Settings::from_report, 3, 1666, Some(1));
    sealed(d5next::Settings::from_report, 3, 809, None);
    sealed(d5next::Names::from_report, 8, 773, None);

    let any = (1, [0, 0]);
    unsealed(octo::Status::parse, 1, &[327], true, any);
    unsealed(quadro::Status::parse, 1, &[161], true, any);
    unsealed(highflow::Status::parse, 1, &[117], true, any);
    unsealed(farbwerk360::Status::parse, 1, &[90], true, any);
    unsealed(d5next::Status::parse, 1, &[118], true, any);
    unsealed(leakshield::Status::parse, 1, &[315], true, any);
    unsealed(ampinel::Status::parse, 1, &[544], false, any);
    unsealed(aquastream::Status::parse, 1, &[104], false, any);
    unsealed(aquastream_xt::Settings::parse, 6, &[51, 52, 66], false, any);
    unsealed(
        farbwerk_usb::Status::parse,
        1,
        &[139, 140],
        false,
        (1, [0, 4]),
    );

    let serial = 0x1234_u16;
    let at = |offset| (offset, serial.to_le_bytes());
    let pump = |r: &[u8]| aquastream_xt::Status::parse(r, serial);
    unsealed(pump, 4, &[66], false, at(0x3A));
    let meter = |r: &[u8]| highflow_usb::Status::parse(r, serial);
    unsealed(meter, 2, &[50, 118], false, at(0x09));
    let controller = |r: &[u8]| poweradjust3::Status::parse(r, serial);
    unsealed(controller, 3, &[49, 50], false, at(0x27));
}
