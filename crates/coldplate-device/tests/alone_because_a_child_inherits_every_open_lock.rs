use std::fs::{self, File};
use std::io;
use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::process::{Command, id};

use coldplate_device::hidraw::Hidraw;

struct StandIn(PathBuf);

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn a_stopped_writer_keeps_the_reservation_until_exit() {
    let folder = std::env::temp_dir().canonicalize().unwrap();
    let file = StandIn(folder.join(format!("coldplate-stopped-writer-{}", id())));
    let path = &file.0;
    File::create(path).unwrap();
    let writer = Hidraw::open_direct(path).unwrap();
    let number = fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .find(|open| fs::read_link(open.path()).is_ok_and(|target| target == *path))
        .and_then(|open| open.file_name().to_str()?.parse().ok())
        .unwrap();
    // SAFETY: the number belongs to `writer`, which stays open past the clone.
    let shared = unsafe { BorrowedFd::borrow_raw(number) }
        .try_clone_to_owned()
        .unwrap();
    let mut child = Command::new("sh")
        .args(["-c", "kill -STOP $$"])
        .stdin(shared)
        .spawn()
        .unwrap();
    drop(writer);
    let pid = child.id() as libc::pid_t;
    let mut status = 0;
    // SAFETY: pid belongs to this child and status is writable for the call.
    let waited = unsafe { libc::waitpid(pid, &raw mut status, libc::WUNTRACED) };
    if waited == pid && !libc::WIFSTOPPED(status) {
        panic!("writer exited before it stopped: {status}");
    }
    let refused = Hidraw::open_for_service(path, false).err();
    let read = Hidraw::open_read_only(path);
    let killed = child.kill();
    let exited = child.wait();
    assert_eq!(waited, pid);
    killed.unwrap();
    exited.unwrap();
    assert_eq!(refused.unwrap().kind(), io::ErrorKind::ResourceBusy);
    drop(read.unwrap());
    drop(Hidraw::open_for_service(path, true).unwrap());
    drop(Hidraw::open_direct(path).unwrap());
}
