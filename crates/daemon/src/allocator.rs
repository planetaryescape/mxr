#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn purge_unused() {
    let _ = purge_jemalloc_arenas();
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
pub(crate) fn purge_unused() {}

#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
#[expect(
    unsafe_code,
    reason = "mallctl flushes thread caches and purges idle jemalloc arena dirty pages back to the OS"
)]
fn purge_jemalloc_arenas() -> Result<(), i32> {
    let flush_rc = unsafe {
        tikv_jemalloc_sys::mallctl(
            c"thread.tcache.flush".as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    let purge_rc = unsafe {
        tikv_jemalloc_sys::mallctl(
            c"arena.4096.purge".as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if flush_rc != 0 {
        return Err(flush_rc);
    }
    if purge_rc != 0 {
        return Err(purge_rc);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_unused_succeeds() {
        purge_unused();
        #[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
        assert_eq!(purge_jemalloc_arenas(), Ok(()));
    }
}
