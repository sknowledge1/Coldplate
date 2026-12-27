use std::any::Any;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use coldplate_device::hidraw::{Found, HeldByColdplate, Hidraw, held_by};
use coldplate_device::octo::Octo;

use crate::usb_readings::{Input, InputReport};

type Job = Box<dyn Any>;
type Opener = fn(&Path, bool) -> Result<Job, String>;

fn boxed<T: 'static, E: ToString>(opened: Result<T, E>) -> Result<Job, String> {
    opened
        .map(|job| Box::new(job) as Job)
        .map_err(|e| e.to_string())
}

fn found(node: &Path) -> Found {
    Found {
        product_id: 0,
        name: String::new(),
        serial: String::new(),
        driver: String::new(),
        node: Some(node.to_owned()),
        hid: PathBuf::new(),
        usb_interface: String::new(),
    }
}

fn input<R: InputReport>(node: &Path, _: bool) -> Result<Job, String> {
    boxed(<Hidraw as Input<R>>::open(&found(node)))
}

fn jobs() -> [(&'static str, &'static [bool], Opener); 9] {
    [
        ("OCTO port", &[true], |node, _| {
            boxed(crate::server::open_octo(node))
        }),
        ("QUADRO write", &[true], |node, _| {
            boxed(crate::quadro::write::open(node))
        }),
        ("high flow NEXT", &[false, true], |node, writing| {
            boxed(crate::highflow::open(&found(node), writing))
        }),
        (
            "AMPINEL",
            &[false],
            input::<coldplate_proto::ampinel::Status>,
        ),
        (
            "farbwerk USB",
            &[false],
            input::<coldplate_proto::farbwerk_usb::Status>,
        ),
        ("farbwerk 360", &[false, true], |node, writing| {
            boxed(crate::farbwerk::open(node, writing))
        }),
        ("D5 NEXT", &[false, true], |node, writing| {
            boxed(crate::d5next::open(node, writing))
        }),
        ("aquaero", &[false, true], |node, writing| {
            boxed(crate::aquaero::open(node, writing))
        }),
        ("aquaero 4", &[false, true], |node, writing| {
            boxed(crate::aquaero4::names::open(node, writing))
        }),
    ]
}

#[test]
fn each_service_job_and_a_direct_write_refuse_each_other() {
    let _no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
    let path = std::env::temp_dir().join(format!("coldplate-jobs-{}", std::process::id()));
    File::create(&path).unwrap();
    for (name, modes, open) in jobs() {
        for &writing in modes {
            let job = open(&path, writing).unwrap();
            let refused = Octo::open_read_write(&path).err().unwrap();
            assert_eq!(
                held_by(&refused),
                Some(HeldByColdplate::Service),
                "{name}, writing {writing}"
            );
            drop(job);
            let direct = Octo::open_read_write(&path).unwrap();
            assert!(open(&path, writing).is_err(), "{name}, writing {writing}");
            drop(direct);
        }
    }
    fs::remove_file(&path).unwrap();
}
