//! DllMain must remain small on ALL notification paths, including DLL_THREAD_ATTACH.
//! No path buffers, Rust thread setup, file IO, game hooks, or waits under loader lock.
use crate::win32::{HANDLE, HMODULE};
use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateThread(
        attributes: *const c_void,
        stack_size: usize,
        start: unsafe extern "system" fn(*mut c_void) -> u32,
        parameter: *mut c_void,
        flags: u32,
        thread_id: *mut u32,
    ) -> HANDLE;
    fn CloseHandle(handle: HANDLE) -> i32;
}

// Hard boundary: LTO must not inline worker initialization into DllMain.
#[inline(never)]
unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    crate::guard("startup worker", || {
        if let Some(dir) = crate::module_path(parameter)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        {
            crate::run(dir, parameter as usize);
        }
    });
    0
}

#[inline(never)]
pub fn attach(module: HMODULE) -> i32 {
    // Thread execution starts after Windows releases the loader lock. Do not join.
    // Keep thread notifications enabled: the statically linked CRT needs them.
    let thread = unsafe {
        CreateThread(
            std::ptr::null(),
            4 * 1024 * 1024,
            worker,
            module,
            0x10000, // STACK_SIZE_PARAM_IS_A_RESERVATION
            std::ptr::null_mut(),
        )
    };
    if thread.is_null() {
        return 0;
    }
    unsafe { CloseHandle(thread) };
    1
}
