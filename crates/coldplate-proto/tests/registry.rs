use coldplate_proto::devices::{KNOWN, Reports, Support, lookup, shown_name};
use coldplate_proto::{highflow_usb, octo, quadro};

#[test]
fn definitions_register_each_product_once_with_its_reports() {
    for device in KNOWN {
        assert_eq!(lookup(device.product_id), Some(&device));
        if device.reports.save.is_some() {
            assert!(device.reports.settings.is_some());
        }
    }
    let octo = lookup(octo::USB_PRODUCT_ID).unwrap();
    assert_eq!(octo.support, Support::Full);
    assert_eq!(octo.reports.settings, Some(3));
    let quadro = lookup(quadro::USB_PRODUCT_ID).unwrap();
    assert_eq!(quadro.support, Support::Recognised);
    assert!(quadro.reports.names.is_some());
    assert_eq!(
        lookup(coldplate_proto::devices::TUBEMETER).unwrap().reports,
        Reports::default()
    );
}

#[test]
fn a_device_is_named_without_its_maker() {
    for maker in [
        "",
        "aquacomputer ",
        "Aqua Computer ",
        "Aqua Computer GmbH & Co. KG ",
    ] {
        let carried = format!("{maker}OCTO");
        assert_eq!(shown_name(octo::USB_PRODUCT_ID, &carried), "OCTO");
        assert_eq!(shown_name(octo::USB_PRODUCT_ID, maker), "OCTO");
        let meter = highflow_usb::flow_meter_name(&format!("{maker} High  Flow USB"));
        assert_eq!(meter, Some("high flow USB"));
    }
}
