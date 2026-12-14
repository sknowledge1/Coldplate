use std::collections::BTreeSet;
use std::path::Path;

macro_rules! refused {
    ($($owner:ty => $($write:ident $(as $shape:ty)?),+;)+) => {
        [$($({
            #[expect(
                clippy::disallowed_methods,
                reason = "names a listed write, so an entry that names nothing fails"
            )]
            let _ = <$owner>::$write $(as $shape)?;
            concat!(stringify!($owner), "::", stringify!($write))
        }),+),+]
    };
}

#[test]
fn clippy_refuses_each_listed_write() {
    let named: BTreeSet<String> = refused! {
        coldplate_device::hidraw::Hidraw => set_feature_report, write_output_report;
        coldplate_device::usbfs::Interface => bulk_out;
        coldplate_device::aquaero::Aquaero =>
            change_fan as fn(_, _, _, _, fn(&_) -> _, fn(_) -> _) -> _, write_settings, set_speed;
        coldplate_device::d5next::D5Next => write_settings, save;
        coldplate_device::farbwerk360::Farbwerk360 => write_settings, save;
        coldplate_device::highflow::HighFlow =>
            write_settings, write_names, save, reset_volume, reset_and_check_volume;
        coldplate_device::leakshield::LeakShieldFeed => send;
        coldplate_device::octo::Octo => write_settings, write_names, save;
        coldplate_device::octo::OctoBulk =>
            send_software_sensors, send_overrides, send_screen, send_sound;
        coldplate_device::quadro::Feed => send;
        coldplate_device::quadro::Quadro => write_settings, write_names, save;
        dyn crate::session::Port =>
            write_settings, write_names, save, send_software_sensors, send_overrides,
            send_screen, send_sound;
    }
    .into_iter()
    .map(|path| path.replace("dyn crate::", "coldplate_engine::"))
    .collect();
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let shadowing = crate_dir
        .ancestors()
        .take(2)
        .flat_map(|dir| [dir.join("clippy.toml"), dir.join(".clippy.toml")])
        .chain(
            crate_dir
                .ancestors()
                .nth(2)
                .map(|root| root.join(".clippy.toml")),
        )
        .find(|file| file.exists());
    assert_eq!(shadowing, None);
    let config: toml::Table = include_str!("../../../clippy.toml").parse().unwrap();
    let paths: Vec<&str> = config["disallowed-methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap())
        .collect();
    let mut seen = BTreeSet::new();
    let doubled: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|path| !seen.insert(*path))
        .collect();
    assert_eq!(doubled, Vec::<&str>::new());
    let listed: BTreeSet<String> = paths
        .iter()
        .filter(|path| {
            !path.starts_with("std::")
                && !path.starts_with("coldplatectl::")
                && !path.starts_with("coldplate_engine::quadro::write::")
        })
        .map(|path| (*path).to_owned())
        .collect();
    assert_eq!(
        named.symmetric_difference(&listed).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
}
