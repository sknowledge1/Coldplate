use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);
static ENDS: AtomicBool = AtomicBool::new(false);

extern "C" fn ask_to_stop(signal: libc::c_int) {
    ASKED.store(true, Ordering::Relaxed);
    if signal != libc::SIGINT {
        ENDS.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct Signals;

impl Signals {
    pub fn heed() -> Self {
        ASKED.store(false, Ordering::Relaxed);
        let handler: extern "C" fn(libc::c_int) = ask_to_stop;
        Self::set(handler as libc::sighandler_t);
        Self
    }

    fn set(handler: libc::sighandler_t) {
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
            // SAFETY: the handler is the default or only stores into atomics,
            // which is allowed in a signal handler.
            unsafe { libc::signal(signal, handler) };
        }
    }

    pub fn asked() -> bool {
        ASKED.load(Ordering::Relaxed)
    }

    pub fn ends() -> bool {
        ENDS.load(Ordering::Relaxed)
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        Self::set(libc::SIG_DFL);
    }
}

pub(crate) fn forget_typed() {
    // SAFETY: the call takes no pointer and fails harmlessly without a terminal.
    unsafe { libc::tcflush(0, libc::TCIFLUSH) };
}
