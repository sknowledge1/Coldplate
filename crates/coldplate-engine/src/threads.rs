use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use coldplate_ipc::i18n::trf;

pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    thread::Builder::new().name(name.to_string()).spawn(work)
}

pub fn start<T: Send + 'static>(
    name: &str,
    value: T,
    work: impl FnOnce(T) + Send + 'static,
) -> Result<(), (T, io::Error)> {
    let slot = Arc::new(Mutex::new(Some(value)));
    let given = Arc::clone(&slot);
    let started = spawn(name, move || {
        let value = given.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(value) = value {
            work(value);
        }
    });
    match started {
        Ok(_) => Ok(()),
        Err(error) => match slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
            Some(value) => Err((value, error)),
            None => Ok(()),
        },
    }
}

pub fn problem(error: &io::Error) -> String {
    // i18n: why something was not done; {0} is what the system said went wrong
    trf("the service cannot start a thread: {0}", &[error])
}
