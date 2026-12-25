pub mod aquaero {
    pub const USB_PRODUCT_ID: u16 = 0xf001;
    pub const NAME: &str = "aquaero";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[2009],
        reported: &[2104],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_MIN_LEN: usize = 871;
    pub const SETTINGS_REPORT_ID: u8 = 11;
    pub const SETTINGS_REPORT_LEN: usize = 2707;
}
pub mod aquaduct_iv_v {
    pub const USB_PRODUCT_ID: u16 = 0xf002;
    pub const NAME: &str = "aquaduct mark IV / V";
}
pub mod high_flow_usb {
    pub const USB_PRODUCT_ID: u16 = 0xf003;
    pub const NAME: &str = "high flow USB / MPS";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1012],
    };
    pub const STATUS_REPORT_ID: u8 = 2;
    pub const STATUS_REPORT_LEN: usize = 118;
    pub const STATUS_REPORT_LENS: [usize; 2] = [50, 118];
}
pub mod farbwerk_usb {
    pub const USB_PRODUCT_ID: u16 = 0xf00a;
    pub const NAME: &str = "farbwerk";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1009],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LENS: [usize; 2] = [139, 140];
}
pub mod aquastream_ultimate {
    pub const USB_PRODUCT_ID: u16 = 0xf00b;
    pub const NAME: &str = "aquastream ULTIMATE";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1011],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LEN: usize = 104;
}
pub mod vision {
    pub const USB_PRODUCT_ID: u16 = 0xf00c;
    pub const NAME: &str = "VISION";
}
pub mod quadro {
    pub const USB_PRODUCT_ID: u16 = 0xf00d;
    pub const NAME: &str = "QUADRO";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1028, 1032, 1033, 1034],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_MIN_LEN: usize = 161;
    pub const STATUS_FIRMWARE_OFFSET: usize = 13;
    pub const SETTINGS_REPORT_ID: u8 = 3;
    pub const SETTINGS_REPORT_LEN: usize = 961;
    pub const NAMES_REPORT_ID: u8 = 8;
    pub const NAMES_REPORT_LEN: usize = 1013;
    pub const BACKUP_FORMAT: &str = "coldplate-quadro-1";
    pub const STRUCTURE_VERSION: u16 = 3;
    pub const FANS: usize = 4;
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Feature;
    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];
}
pub mod d5_next {
    pub const USB_PRODUCT_ID: u16 = 0xf00e;
    pub const NAME: &str = "D5 NEXT";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1019],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_MIN_LEN: usize = 118;
    pub const SETTINGS_REPORT_ID: u8 = 3;
    pub const SETTINGS_REPORT_LEN: usize = 809;
    pub const NAMES_REPORT_ID: u8 = 8;
    pub const NAMES_REPORT_LEN: usize = 773;
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Feature;
    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];
}
pub mod farbwerk_360 {
    pub const USB_PRODUCT_ID: u16 = 0xf010;
    pub const NAME: &str = "farbwerk 360";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1022, 1025],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LEN: usize = 182;
    pub const STATUS_REPORT_MIN_LEN: usize = 90;
    pub const SETTINGS_REPORT_ID: u8 = 3;
    pub const SETTINGS_REPORT_LEN: usize = 1666;
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Output;
    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];
}
pub mod octo {
    pub const USB_PRODUCT_ID: u16 = 0xf011;
    pub const NAME: &str = "OCTO";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[1021],
        reported: &[1019, 1020],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LEN: usize = 327;
    pub const STATUS_FIRMWARE_OFFSET: usize = 13;
    pub const SETTINGS_REPORT_ID: u8 = 3;
    pub const SETTINGS_REPORT_LEN: usize = 1631;
    pub const NAMES_REPORT_ID: u8 = 8;
    pub const NAMES_REPORT_LEN: usize = 1013;
    pub const BACKUP_FORMAT: &str = "octo";
    pub const STRUCTURE_VERSION: u16 = 2;
    pub const FANS: usize = 8;
    pub const OVERRIDE_FROM: u16 = 1017;
    pub const USB_FIX: u16 = 1019;
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Output;
    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];
}
pub mod high_flow_next {
    pub const USB_PRODUCT_ID: u16 = 0xf012;
    pub const NAME: &str = "high flow NEXT";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1017],
    };
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LEN: usize = 164;
    pub const STATUS_REPORT_MIN_LEN: usize = 117;
    pub const SETTINGS_REPORT_ID: u8 = 3;
    pub const SETTINGS_REPORT_LEN: usize = 682;
    pub const NAMES_REPORT_ID: u8 = 8;
    pub const NAMES_REPORT_LEN: usize = 773;
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Output;
    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];
}
pub mod leakshield {
    pub const USB_PRODUCT_ID: u16 = 0xf014;
    pub const NAME: &str = "LEAKSHIELD";
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_MIN_LEN: usize = 315;
}
pub mod ampinel {
    pub const USB_PRODUCT_ID: u16 = 0xf015;
    pub const NAME: &str = "AMPINEL";
    pub const STATUS_REPORT_ID: u8 = 1;
    pub const STATUS_REPORT_LEN: usize = 544;
}
pub mod aquaero_4 {
    pub const USB_PRODUCT_ID: u16 = 0xf0b0;
    pub const NAME: &str = "aquaero 4";
}
pub mod tubemeter {
    pub const USB_PRODUCT_ID: u16 = 0xf0b1;
    pub const NAME: &str = "tubemeter";
}
pub mod aquastream_xt {
    pub const USB_PRODUCT_ID: u16 = 0xf0b6;
    pub const NAME: &str = "aquastream XT";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1017],
    };
    pub const STATUS_REPORT_ID: u8 = 4;
    pub const STATUS_REPORT_LEN: usize = 66;
    pub const SETTINGS_REPORT_ID: u8 = 6;
    pub const SETTINGS_REPORT_LENS: [usize; 3] = [51, 52, 66];
    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::Feature;
    pub const SECONDARY_REPORT: [u8; 4] = [2, 5, 0, 0];
}
pub mod aquaduct_ii_iii {
    pub const USB_PRODUCT_ID: u16 = 0xf0b8;
    pub const NAME: &str = "aquaduct mark II / III";
}
pub mod poweradjust_3 {
    pub const USB_PRODUCT_ID: u16 = 0xf0bd;
    pub const NAME: &str = "poweradjust 3";
    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {
        tested: &[],
        reported: &[1010],
    };
    pub const STATUS_REPORT_ID: u8 = 3;
    pub const STATUS_REPORT_LEN: usize = 50;
    pub const STATUS_REPORT_LENS: [usize; 2] = [49, 50];
}
pub const TEMPERATURE_SENSORS: usize = 4;
pub const SOFTWARE_SENSORS: usize = 16;
pub const CURVE_POINTS: usize = 16;
