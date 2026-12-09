use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub fn path() -> Option<PathBuf> {
    Some(coldplate_ipc::socket_path()?.parent()?.join("window.sock"))
}

pub fn raise_other(path: &Path, token: Option<&str>) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let request = match token.filter(|token| !token.contains(char::is_whitespace)) {
        Some(token) => format!("show {token}\n"),
        None => "show\n".to_string(),
    };
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = [0u8; 3];
    stream.read_exact(&mut answer).is_ok() && &answer == b"ok\n"
}

pub fn listen(path: &Path, asked: impl Fn(Option<String>) + Send + 'static) -> bool {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::remove_file(path);
    let Ok(listener) = UnixListener::bind(path) else {
        return false;
    };
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(error) if error.kind() == ErrorKind::ConnectionAborted => continue,
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut request = String::new();
            let read = BufReader::new((&stream).take(1024)).read_line(&mut request);
            let mut words = request.split_whitespace();
            if read.is_ok() && words.next() == Some("show") {
                asked(words.next().map(str::to_string));
                let _ = stream.write_all(b"ok\n");
            }
        }
    });
    true
}
