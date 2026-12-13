use std::path::{Path, PathBuf};

const DOCUMENTS: &str = "/run/user";
const HOST_PATH: &std::ffi::CStr = c"user.document-portal.host-path";

pub fn outside(path: &Path) -> PathBuf {
    if !path.starts_with(DOCUMENTS) {
        return path.to_path_buf();
    }
    path.ancestors()
        .take_while(|base| base.starts_with(DOCUMENTS))
        .find_map(|base| {
            let rest = path.strip_prefix(base).ok()?;
            let host = host_path(base)?;
            Some(if rest.as_os_str().is_empty() {
                host
            } else {
                host.join(rest)
            })
        })
        .unwrap_or_else(|| path.to_path_buf())
}

fn host_path(path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    let file = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut bytes = vec![0u8; 4096];
    // SAFETY: both names are valid C strings for the length of the call, and
    // `getxattr` writes at most `bytes.len()` bytes into `bytes`.
    let length = unsafe {
        libc::getxattr(
            file.as_ptr(),
            HOST_PATH.as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    bytes.truncate(usize::try_from(length).ok()?);
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes))).filter(|host| host.is_absolute())
}
