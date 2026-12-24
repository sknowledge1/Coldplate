use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, STD_INPUT_HANDLE, SetStdHandle,
};

pub fn attach() {
    if std::env::args_os().len() > 1 {
        // SAFETY: both calls take plain values. The shell keeps its input, so nothing here reads it.
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
                let _ = SetStdHandle(STD_INPUT_HANDLE, HANDLE::default());
            }
        }
    }
}
