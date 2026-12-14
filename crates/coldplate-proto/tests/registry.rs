use coldplate_proto::devices::{KNOWN, Reports, Support, lookup};
use coldplate_proto::{octo, quadro};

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
