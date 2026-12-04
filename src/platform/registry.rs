//! Values under `HKEY_CURRENT_USER`.

use std::io;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};

use super::wide;

/// Creates the key if it does not exist.
pub fn set_string(key: &str, name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    // SAFETY: all three are NUL-terminated and outlive the call, and the size
    // is that of `value` in bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            size_of_val(value.as_slice()) as u32,
        )
    };
    check(status)
}

/// `None` if there is no such string value.
pub fn get_string(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = 0_u32;
    let read = |data: *mut u16, bytes: &mut u32| {
        // SAFETY: `key` and `name` are NUL-terminated and outlive the call, and
        // `data` is either null or has room for `bytes` bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.cast(),
                bytes,
            )
        }
    };

    // The first call only reports the size.
    if read(std::ptr::null_mut(), &mut bytes) != ERROR_SUCCESS {
        return None;
    }
    let mut value = vec![0_u16; (bytes as usize).div_ceil(2)];
    if read(value.as_mut_ptr(), &mut bytes) != ERROR_SUCCESS {
        return None;
    }
    let end = value.iter().position(|&unit| unit == 0);
    value.truncate(end.unwrap_or(value.len()));
    Some(String::from_utf16_lossy(&value))
}

/// `None` if there is no such binary value.
pub fn get_binary(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = 0_u32;
    let read = |data: *mut u8, bytes: &mut u32| {
        // SAFETY: `key` and `name` are NUL-terminated and outlive the call, and
        // `data` is either null or has room for `bytes` bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                data.cast(),
                bytes,
            )
        }
    };

    // The first call only reports the size.
    if read(std::ptr::null_mut(), &mut bytes) != ERROR_SUCCESS {
        return None;
    }
    let mut value = vec![0_u8; bytes as usize];
    if read(value.as_mut_ptr(), &mut bytes) != ERROR_SUCCESS {
        return None;
    }
    value.truncate(bytes as usize);
    Some(value)
}

/// Creates the key if it does not exist.
#[cfg(test)]
pub fn set_binary(key: &str, name: &str, value: &[u8]) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::REG_BINARY;

    let (key, name) = (wide(key), wide(name));
    // SAFETY: `key` and `name` are NUL-terminated, all three outlive the call,
    // and the size is that of `value` in bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_BINARY,
            value.as_ptr().cast(),
            value.len() as u32,
        )
    };
    check(status)
}

/// Succeeds if the value was not there.
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both are NUL-terminated and outlive the call.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    match status {
        ERROR_FILE_NOT_FOUND => Ok(()),
        status => check(status),
    }
}

/// Removes a test key and everything in it.
#[cfg(test)]
pub fn delete_key(key: &str) {
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    let key = wide(key);
    // SAFETY: it is NUL-terminated and outlives the call. Failing only means
    // there was nothing to remove.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
}

fn check(status: u32) -> io::Result<()> {
    match status {
        ERROR_SUCCESS => Ok(()),
        status => Err(io::Error::from_raw_os_error(status as i32)),
    }
}
