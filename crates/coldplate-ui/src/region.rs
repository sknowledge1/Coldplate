//! What the region of the user says about numbers.

use std::ffi::CStr;
use std::ptr;

/// Whether people here write 12,5 instead of 12.5.
pub fn decimal_comma() -> bool {
    // SAFETY: the name is a C string and a null base asks for a new locale.
    let locale = unsafe { libc::newlocale(libc::LC_NUMERIC_MASK, c"".as_ptr(), ptr::null_mut()) };
    if locale.is_null() {
        return false;
    }
    // SAFETY: the locale is alive, and the C string it gives is read before the locale is freed.
    unsafe {
        let sign = CStr::from_ptr(libc::nl_langinfo_l(libc::RADIXCHAR, locale));
        let comma = sign == c",";
        libc::freelocale(locale);
        comma
    }
}
