use std::{fs::{File, OpenOptions}, io::Write, path::Path, sync::Mutex, time::{SystemTime, UNIX_EPOCH}};
static FILE: Mutex<Option<File>> = Mutex::new(None);
pub fn init(dir: &Path) {
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(dir.join("quicksave_ring.log")) {
        *FILE.lock().unwrap() = Some(f);
    }
    write_line(&format!("=== quicksave_ring {} (experimental), build 1.0.2.1 ===", env!("CARGO_PKG_VERSION")));
}
pub fn write_line(s: &str) {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if let Ok(mut f) = FILE.lock() { if let Some(f) = f.as_mut() { let _ = writeln!(f,"[{t}] {s}"); let _ = f.flush(); } }
}
#[macro_export] macro_rules! log_msg {
    ($($arg:tt)*) => { $crate::log::write_line(&format!($($arg)*)) };
}
