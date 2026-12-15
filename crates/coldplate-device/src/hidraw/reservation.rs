use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

use coldplate_i18n::{tr, trf};

const RESERVED_BYTE: libc::off_t = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldByColdplate {
    Program,
    Service,
    DirectWrite,
}

impl std::fmt::Display for HeldByColdplate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self {
            Self::Program => tr("the device was busy"),
            Self::Service => tr("a shared lock prevented the write"),
            Self::DirectWrite => tr("an exclusive lock prevented access to the device"),
        })
    }
}

impl std::error::Error for HeldByColdplate {}

pub(super) fn busy(holder: HeldByColdplate) -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, holder)
}

pub fn held_by(error: &io::Error) -> Option<HeldByColdplate> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<HeldByColdplate>())
        .copied()
}

pub(super) fn share(file: &File) -> io::Result<()> {
    if take(file, libc::F_RDLCK)? {
        Ok(())
    } else {
        Err(busy(HeldByColdplate::DirectWrite))
    }
}

pub(super) fn take_alone(file: &File, path: &Path) -> io::Result<()> {
    take_alone_with(file, path, || fs::read_to_string("/proc/self/mountinfo"))
}

fn take_alone_with(
    file: &File,
    path: &Path,
    mountinfo: impl FnOnce() -> io::Result<String>,
) -> io::Result<()> {
    seen_by_every_installation(file, path, mountinfo)?;
    if take(file, libc::F_WRLCK)? {
        return Ok(());
    }
    Err(conflict(file))
}

fn conflict(file: &File) -> io::Error {
    let holder = match lock(file, libc::F_OFD_GETLK, libc::F_WRLCK, RESERVED_BYTE, 1) {
        Ok(found) if found.l_type == libc::F_RDLCK as libc::c_short => HeldByColdplate::Service,
        Ok(found) if found.l_type == libc::F_WRLCK as libc::c_short => HeldByColdplate::DirectWrite,
        _ => HeldByColdplate::Program,
    };
    busy(holder)
}

fn take(file: &File, kind: libc::c_int) -> io::Result<bool> {
    match lock(file, libc::F_OFD_SETLK, kind, RESERVED_BYTE, 1) {
        Ok(_) => Ok(true),
        Err(error) if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn lock(
    file: &File,
    command: libc::c_int,
    kind: libc::c_int,
    start: libc::off_t,
    len: libc::off_t,
) -> io::Result<libc::flock> {
    let mut lock = libc::flock {
        l_type: kind as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
        l_start: start,
        l_len: len,
        l_pid: 0,
    };
    // SAFETY: `lock` is a valid, exclusively borrowed `struct flock`, which
    // is what F_OFD_SETLK and F_OFD_GETLK read and, for GETLK, fill in.
    // F_UNLCK through F_OFD_SETLK reads it the same way.
    if unsafe { libc::fcntl(file.as_raw_fd(), command, &raw mut lock) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(lock)
}

fn seen_by_every_installation(
    file: &File,
    path: &Path,
    mountinfo: impl FnOnce() -> io::Result<String>,
) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.file_type().is_char_device() || on_devtmpfs(&mountinfo()?, metadata.dev()) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        // i18n: {0} is a device file such as /dev/hidraw3; a container can make its own copy of it
        trf(
            "{0} is not the system's own device file, so a Coldplate service elsewhere could not see this write. Nothing was written. Run coldplatectl from a normal terminal",
            &[&path.display()],
        ),
    ))
}

fn on_devtmpfs(mountinfo: &str, dev: u64) -> bool {
    let wanted = format!("{}:{}", libc::major(dev), libc::minor(dev));
    mountinfo.lines().any(|line| {
        line.split(' ').nth(2) == Some(wanted.as_str())
            && line
                .split_once(" - ")
                .and_then(|(_, rest)| rest.split(' ').next())
                == Some("devtmpfs")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::hidraw::tests::StandIn;

    #[test]
    fn an_unrelated_lock_does_not_identify_a_service_or_a_direct_writer() {
        let path = StandIn::new("unrelated-reservation");
        let unrelated = File::options().read(true).write(true).open(&*path).unwrap();
        let writer = File::options().read(true).write(true).open(&*path).unwrap();
        for kind in [libc::F_RDLCK, libc::F_WRLCK] {
            lock(&unrelated, libc::F_SETLK, kind, RESERVED_BYTE, 1).unwrap();
            let error = take_alone(&writer, &path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
            let text = error.to_string();
            assert!(!text.contains("service"), "{text}");
            assert!(!text.contains("direct write"), "{text}");
            assert_eq!(take_alone(&writer, &path).unwrap_err().kind(), error.kind());
        }
        drop(unrelated);
        take_alone(&writer, &path).unwrap();
    }

    #[test]
    fn release_before_inspection_still_refuses_the_write() {
        let path = StandIn::new("released-reservation");
        let reader = File::open(&*path).unwrap();
        let writer = File::options().read(true).write(true).open(&*path).unwrap();
        share(&reader).unwrap();
        assert!(!take(&writer, libc::F_WRLCK).unwrap());
        drop(reader);
        let error = conflict(&writer);
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(held_by(&error), Some(HeldByColdplate::Program));
        assert!(!error.to_string().contains("Coldplate"));
        take_alone(&writer, &path).unwrap();
    }

    const MOUNTS: &str = "\
22 1 0:5 / /dev rw,nosuid shared:2 - devtmpfs devtmpfs rw,size=4096k,mode=755
25 22 0:24 / /dev/shm rw,nosuid,nodev shared:3 - tmpfs tmpfs rw
900 800 0:91 / /dev rw,nosuid - tmpfs tmpfs rw,mode=755
";

    #[test]
    fn only_a_node_on_the_systems_devtmpfs_can_be_written_directly() {
        assert!(on_devtmpfs(MOUNTS, 5));
        assert!(!on_devtmpfs(MOUNTS, 24));
        assert!(!on_devtmpfs(MOUNTS, 91));
        assert!(on_devtmpfs(
            "30 1 511:1048575 / /dev rw - devtmpfs devtmpfs rw",
            libc::makedev(511, 1_048_575)
        ));
    }

    #[test]
    fn a_direct_write_to_a_device_file_outside_the_systems_devtmpfs_is_refused() {
        let null = File::options().write(true).open("/dev/null").unwrap();
        let mounts = || Ok(MOUNTS.replace("devtmpfs", "tmpfs"));
        let refused = take_alone_with(&null, Path::new("/dev/null"), mounts)
            .err()
            .unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
    }
}
