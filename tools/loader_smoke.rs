//! Standalone host that exercises REAL LoadLibrary and Windows DLL notifications.
//! Run in a child process. The test DLL must have an intentionally invalid INI so
//! its worker stops before save discovery, image scanning, or installing any hooks.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::PathBuf};
type Handle = *mut c_void;
#[link(name="kernel32")]
unsafe extern "system" {
    fn SetErrorMode(mode:u32)->u32;
    fn LoadLibraryW(path:*const u16)->Handle;
    fn CreateThread(attrs:*const c_void,size:usize,start:unsafe extern "system" fn(*mut c_void)->u32,param:*mut c_void,flags:u32,id:*mut u32)->Handle;
    fn WaitForSingleObject(handle:Handle,ms:u32)->u32;
    fn GetExitCodeThread(handle:Handle,code:*mut u32)->i32;
    fn CloseHandle(handle:Handle)->i32;
}
unsafe extern "system" fn trivial(_:Handle)->u32 { 42 }
unsafe extern "system" fn load_on_small_stack(path:Handle)->u32 {
    if unsafe{LoadLibraryW(path as *const u16)}.is_null() { 1 } else { 42 }
}
fn thread(start:unsafe extern "system" fn(Handle)->u32,param:Handle) {
    let t=unsafe{CreateThread(std::ptr::null(),64*1024,start,param,0x10000,std::ptr::null_mut())};
    assert!(!t.is_null(),"CreateThread failed");
    assert_eq!(unsafe{WaitForSingleObject(t,10000)},0,"thread hung");
    let mut code=0; assert_ne!(unsafe{GetExitCodeThread(t,&mut code)},0);
    unsafe{CloseHandle(t)}; assert_eq!(code,42,"thread failed");
}
fn main() {
    unsafe{SetErrorMode(0x0002 | 0x8000)};
    let mut args=std::env::args_os().skip(1);
    let dll=PathBuf::from(args.next().expect("DLL path"));
    let wide:Vec<u16>=dll.as_os_str().encode_wide().chain([0]).collect();
    if args.next().is_some_and(|s|s=="small-load") {
        thread(load_on_small_stack,wide.as_ptr() as Handle);
        println!("PASS: LoadLibrary on a 64 KiB stack");
    } else {
        assert!(!unsafe{LoadLibraryW(wide.as_ptr())}.is_null(),"LoadLibrary failed");
        // Sleep only in this isolated test host so the invalid-config worker exits.
        std::thread::sleep(std::time::Duration::from_millis(100));
        for _ in 0..32 { thread(trivial,std::ptr::null_mut()); }
        println!("PASS: 32 real attach/detach notification pairs on 64 KiB stacks");
    }
    // The host exits; no game is running and no hooks have been installed.
}
