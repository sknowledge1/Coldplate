macro_rules! refused {
    ($write:expr) => {
        #[expect(
            clippy::disallowed_methods,
            reason = "names a listed write, so an entry that names nothing fails"
        )]
        let _ = $write;
    };
}

pub(crate) use refused;

const _: fn() = || {
    refused!(<coldplate_device::hidraw::Hidraw>::set_feature_report);
    refused!(<coldplate_device::hidraw::Hidraw>::write_output_report);
    refused!(<coldplate_device::usbfs::Interface>::bulk_out);
    refused!(
        <coldplate_device::aquaero::Aquaero>::change_fan
            as fn(_, _, _, _, fn(&_) -> _, fn(_, _) -> _) -> _
    );
    refused!(<coldplate_device::aquaero::AquaeroFeed>::send);
    refused!(coldplate_device::aquastream_xt::apply);
    refused!(<dyn coldplate_device::aquastream_xt::Port>::send);
    refused!(<coldplate_device::d5next::D5Next>::write_settings);
    refused!(<coldplate_device::d5next::D5Next>::write_names);
    refused!(<coldplate_device::d5next::D5Next>::save);
    refused!(<coldplate_device::farbwerk360::Farbwerk360>::write_settings);
    refused!(<coldplate_device::farbwerk360::Farbwerk360>::save);
    refused!(<coldplate_device::highflow::HighFlow>::write_settings);
    refused!(<coldplate_device::highflow::HighFlow>::write_names);
    refused!(<coldplate_device::highflow::HighFlow>::save);
    refused!(<coldplate_device::highflow::HighFlow>::reset_volume);
    refused!(<coldplate_device::highflow::HighFlow>::reset_and_check_volume);
    refused!(<coldplate_device::leakshield::LeakShieldFeed>::send);
    refused!(<coldplate_device::octo::Octo>::write_settings);
    refused!(<coldplate_device::octo::Octo>::write_names);
    refused!(<coldplate_device::octo::Octo>::save);
    refused!(<coldplate_device::octo::OctoBulk>::send_software_sensors);
    refused!(<coldplate_device::octo::OctoBulk>::send_overrides);
    refused!(<coldplate_device::octo::OctoBulk>::send_screen);
    refused!(<coldplate_device::octo::OctoBulk>::send_sound);
    refused!(<coldplate_device::quadro::Feed>::send);
    refused!(<coldplate_device::quadro::Quadro>::write_settings);
    refused!(<coldplate_device::quadro::Quadro>::write_names);
    refused!(<coldplate_device::quadro::Quadro>::save);
    refused!(<dyn crate::session::Port>::write_settings);
    refused!(<dyn crate::session::Port>::write_names);
    refused!(<dyn crate::session::Port>::save);
    refused!(<dyn crate::session::Port>::send_software_sensors);
    refused!(<dyn crate::session::Port>::send_overrides);
    refused!(<dyn crate::session::Port>::send_screen);
    refused!(<dyn crate::session::Port>::send_sound);
};
