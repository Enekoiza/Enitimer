//! Whether the user's session is locked.

use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};

fn is_locked_flags(flags: i32) -> bool {
    u32::try_from(flags) == Ok(WTS_SESSIONSTATE_LOCK)
}

/// Whether the user's session is locked. `false` if Windows cannot tell.
pub fn is_session_locked() -> bool {
    let mut buffer = std::ptr::null_mut();
    let mut bytes = 0;
    // SAFETY: both out parameters are valid for writes; a null server handle
    // means this computer.
    let queried = unsafe {
        WTSQuerySessionInformationW(
            std::ptr::null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
    };
    if queried == 0 || buffer.is_null() {
        return false;
    }

    let info = buffer.cast::<WTSINFOEXW>();
    // SAFETY: the buffer holds at least as many bytes as are read, is suitably
    // aligned, and level 1 is the member filled in when `Level` is 1.
    let locked = unsafe {
        bytes as usize >= size_of::<WTSINFOEXW>()
            && (*info).Level == 1
            && is_locked_flags((*info).Data.WTSInfoExLevel1.SessionFlags)
    };
    // SAFETY: the buffer was allocated by the query and is not used afterwards.
    unsafe { WTSFreeMemory(buffer.cast()) };
    locked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_flags_map_to_locked() {
        assert!(is_locked_flags(0));
        assert!(!is_locked_flags(1));
        // Unknown: better to ring than to stay silent for good.
        assert!(!is_locked_flags(-1));
    }
}
