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
            Self::Program => tr("another Coldplate program is using the device"),
            // i18n: why a device cannot be written directly; the service reads or changes it
            Self::Service => tr("the Coldplate service is using the device"),
            // i18n: why the service cannot use a device for now; coldplatectl is the command-line program
            Self::DirectWrite => tr("a direct write from coldplatectl holds the device"),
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
    if take(file, libc::F_RDLCK, RESERVED_BYTE)? {
        Ok(())
    } else {
        Err(busy(HeldByColdplate::DirectWrite))
    }
}

pub(super) fn take_alone(file: &File, path: &Path) -> io::Result<()> {
    seen_by_every_installation(file, path)?;
    if take(file, libc::F_WRLCK, RESERVED_BYTE)? {
        return Ok(());
    }
    let holder = match lock(file, libc::F_OFD_GETLK, libc::F_WRLCK, RESERVED_BYTE) {
        Ok(found) if found.l_type == libc::F_RDLCK as libc::c_short => HeldByColdplate::Service,
        Ok(found) if found.l_type == libc::F_WRLCK as libc::c_short => HeldByColdplate::DirectWrite,
        _ => HeldByColdplate::Program,
    };
    Err(busy(holder))
}

pub(super) fn take(file: &File, kind: libc::c_int, byte: libc::off_t) -> io::Result<bool> {
    match lock(file, libc::F_OFD_SETLK, kind, byte) {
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
    byte: libc::off_t,
) -> io::Result<libc::flock> {
    let mut lock = libc::flock {
        l_type: kind as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
        l_start: byte,
        l_len: 1,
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

fn seen_by_every_installation(file: &File, path: &Path) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.file_type().is_char_device()
        || on_devtmpfs(&fs::read_to_string("/proc/self/mountinfo")?, metadata.dev())
    {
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
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    let wanted = format!("{major}:{minor}");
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
    }
}
