use std::{os::windows::ffi::OsStrExt, path::Path};

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(name: *const u16, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

pub fn success(directory: &Path) {
    let path = directory.join("quicksave_ring.wav");
    if !path.is_file() {
        crate::log_msg!("Save confirmed; chime file missing: {}", path.display());
        return;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // PlaySound's filename limit includes the terminator. Never fall back to a
    // Windows alert, and yield to an existing PlaySound in the host process.
    if wide.len() > 256 {
        crate::log_msg!("Save confirmed; chime filename exceeds Windows playback limit");
        return;
    }
    const FLAGS: u32 = 0x20000 | 0x1 | 0x2 | 0x10; // FILENAME | ASYNC | NODEFAULT | NOSTOP
    if unsafe { PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), FLAGS) } == 0 {
        crate::log_msg!("Save confirmed; custom chime could not play (missing/invalid WAV, audio unavailable or sound busy)");
    }
}
