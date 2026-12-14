use std::any::Any;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use coldplate_device::hidraw::{Found, HeldByColdplate, held_by};
use coldplate_device::octo::Octo;

type Job = Box<dyn Any>;
type Opener = fn(&Path, bool) -> Result<Job, String>;

fn boxed<T: 'static, E: ToString>(opened: Result<T, E>) -> Result<Job, String> {
    opened
        .map(|job| Box::new(job) as Job)
        .map_err(|e| e.to_string())
}

fn high_flow(node: &Path, writing: bool) -> Result<Job, String> {
    let found = Found {
        product_id: 0,
        name: String::new(),
        serial: String::new(),
        driver: String::new(),
        node: Some(node.to_owned()),
        hid: PathBuf::new(),
        usb_interface: String::new(),
    };
    boxed(crate::highflow::open(&found, writing))
}

fn jobs() -> [(&'static str, &'static [bool], Opener); 6] {
    [
        ("OCTO port", &[true], |node, _| {
            boxed(crate::server::open_octo(node))
        }),
        ("QUADRO write", &[true], |node, _| {
            boxed(crate::quadro::write::open(node))
        }),
        ("high flow NEXT", &[false, true], high_flow),
        ("farbwerk 360", &[false, true], |node, writing| {
            boxed(crate::farbwerk::open(node, writing))
        }),
        ("D5 NEXT", &[false, true], |node, writing| {
            boxed(crate::d5next::open(node, writing))
        }),
        ("aquaero", &[false, true], |node, writing| {
            boxed(crate::aquaero::open(node, writing))
        }),
    ]
}

#[test]
fn each_service_job_and_a_direct_write_refuse_each_other() {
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
