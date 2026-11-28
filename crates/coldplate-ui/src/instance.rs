use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub fn path() -> Option<PathBuf> {
    Some(coldplate_ipc::socket_path()?.parent()?.join("window.sock"))
}

pub fn raise_other(path: &Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(b"show\n").is_err() {
        return false;
    }
    let mut answer = [0u8; 3];
    stream.read_exact(&mut answer).is_ok() && &answer == b"ok\n"
}

pub fn listen(path: &Path, asked: impl Fn() + Send + 'static) -> bool {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::remove_file(path);
    let Ok(listener) = UnixListener::bind(path) else {
        return false;
    };
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut request = [0u8; 5];
            if stream.read_exact(&mut request).is_ok() && &request == b"show\n" {
                asked();
                let _ = stream.write_all(b"ok\n");
            }
        }
    });
    true
}
