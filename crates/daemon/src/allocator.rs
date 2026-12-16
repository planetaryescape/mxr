#[cfg(target_os = "macos")]
pub(crate) fn purge_unused() {
    let _ = purge_jemalloc_arenas();
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn purge_unused() {}

#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "jemalloc on macOS has no background decay thread; mallctl flushes tcache and purges idle arena dirty pages"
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
        #[cfg(target_os = "macos")]
        assert_eq!(purge_jemalloc_arenas(), Ok(()));
    }
}
