//! Display-only prefixes, derived from unb1nd's verified title-formatter hook.
//! No save containers or sidecars are renamed or edited by this module.
use crate::{config::Config,engine,gd,hook,log_msg,mem};
use std::sync::{OnceLock,atomic::{AtomicU64,Ordering::*}};
static PREFIXES:OnceLock<[Option<String>;15]>=OnceLock::new();
static ORIGINAL:AtomicU64=AtomicU64::new(0);
static BASE:AtomicU64=AtomicU64::new(0);
const CAP:usize=128;

fn make_prefixes(cfg:&Config)->[Option<String>;15] {
    let mut prefixes=std::array::from_fn(|_|None);
    let mut order=cfg.slots.clone();
    // Number automatic labels in the same highest-first order as empty saves.
    // This is a COPY: persisted pool order, ownership and rotation are untouched.
    // Explicit custom labels retain their existing configured-pool assignments.
    if cfg.save_names.is_none() {order.sort_unstable_by(|a,b|b.cmp(a));}
    for (i,&slot) in order.iter().enumerate() {
        let label=cfg.save_names.as_ref().map(|n|n[i].clone()).unwrap_or_else(||(i+1).to_string());
        prefixes[slot as usize]=Some(format!("{label} - "));
    }
    prefixes
}
pub fn configure(cfg:&Config) {
    let _=PREFIXES.set(make_prefixes(cfg));
}
fn prefix_title(buf:&mut[u8],prefix:&str) {
    let Some(end)=buf.iter().position(|v|*v==0) else{return};
    let Ok(title)=std::str::from_utf8(&buf[..end]) else{return};
    if title.starts_with(prefix) || prefix.len()+1>=buf.len() {return;}
    let mut keep=title.len().min(buf.len()-1-prefix.len());
    while !title.is_char_boundary(keep) {keep-=1;}
    buf.copy_within(0..keep,prefix.len());
    buf[..prefix.len()].copy_from_slice(prefix.as_bytes());
    buf[prefix.len()+keep]=0;
}
unsafe extern "system" fn title(slot:u32)->*mut u8 {
    let original=ORIGINAL.load(Acquire);
    if original==0 {return std::ptr::null_mut();}
    let f:unsafe extern "system" fn(u32)->*mut u8=unsafe{std::mem::transmute(original as usize)};
    let ptr=unsafe{f(slot)};
    if slot>=15 || !engine::ENABLED.load(Acquire) || engine::OWNED_MASK.load(Acquire)&(1<<slot)==0 {return ptr;}
    let Some(prefix)=PREFIXES.get().and_then(|p|p[slot as usize].as_deref()) else{return ptr};
    let expected=BASE.load(Acquire)+gd::SAVE_SLOT_ARRAY+u64::from(slot)*gd::SAVE_SLOT_STRIDE+0x0c;
    // Refuse to touch any other pointer. Original just formatted this writable buffer.
    if ptr as u64==expected && !ptr.is_null() {
        let buf=unsafe{std::slice::from_raw_parts_mut(ptr,CAP)};
        prefix_title(buf,prefix);
    }
    ptr
}
fn jump(code:&mut Vec<u8>,target:u64) {code.extend([0xff,0x25,0,0,0,0]);code.extend(target.to_le_bytes());}
fn install_at(site:u64)->bool {
    if mem::read_bytes(site,gd::FORMAT_SLOT_TITLE_CODE.len()).as_deref()!=Some(&gd::FORMAT_SLOT_TITLE_CODE) {return false;}
    let Some(stub)=hook::alloc_near(site) else{return false};
    // First FIVE bytes are complete pushes: r14, rsi, rdi, rbx. Preserve the
    // following sub instruction, rather than copying a partial instruction.
    let mut code=Vec::new(); jump(&mut code,title as *const () as u64);
    code.extend_from_slice(&gd::FORMAT_SLOT_TITLE_CODE[..5]); jump(&mut code,site+5);
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(),stub as *mut u8,code.len());
        crate::win32::FlushInstructionCache(crate::win32::GetCurrentProcess(),stub as *const _,code.len());
    }
    ORIGINAL.store(stub+14,Release);
    let Ok(rel)=i32::try_from(stub as i64-(site as i64+5)) else{return false};
    let mut patch:[u8;8]=gd::FORMAT_SLOT_TITLE_CODE[..8].try_into().unwrap();
    patch[0]=0xe9;patch[1..5].copy_from_slice(&rel.to_le_bytes());
    unsafe{hook::store_code8(site,u64::from_le_bytes(patch))}
}
pub fn install(base:u64)->bool {
    BASE.store(base,Release);
    let ok=install_at(base+gd::FORMAT_SLOT_TITLE);
    if ok {log_msg!("Save title prefixes installed; automatic labels number highest physical slot first; custom labels keep pool order");}
    ok
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn automatic_labels_rank_highest_first_without_reordering_the_pool() {
        let mut cfg=Config::default();let old=cfg.slots.clone();
        let p=make_prefixes(&cfg);
        for (slot,label) in [(14,"1 - "),(13,"2 - "),(12,"3 - "),(11,"4 - "),(10,"5 - ")] {
            assert_eq!(p[slot].as_deref(),Some(label));
        }
        assert_eq!(cfg.slots,old);
        cfg.slots=vec![9,4,10,7,8];let p=make_prefixes(&cfg);
        assert_eq!(p[10].as_deref(),Some("1 - "));assert_eq!(p[4].as_deref(),Some("5 - "));
        cfg.save_names=Some(vec!["A".into(),"B".into(),"C".into(),"D".into(),"E".into()]);
        let p=make_prefixes(&cfg);
        assert_eq!(p[9].as_deref(),Some("A - "));assert_eq!(p[10].as_deref(),Some("C - "));
    }
    #[test] fn prefixes_are_bounded_idempotent_and_preserve_utf8() {
        let mut b=[0u8;128]; let text="é".repeat(60);b[..text.len()].copy_from_slice(text.as_bytes());
        prefix_title(&mut b,"1 - "); let first=b;
        prefix_title(&mut b,"1 - ");assert_eq!(b,first);
        let end=b.iter().position(|v|*v==0).unwrap();
        assert!(std::str::from_utf8(&b[..end]).unwrap().starts_with("1 - "));
        let mut no_nul=[b'x';128];prefix_title(&mut no_nul,"1 - ");assert_eq!(no_nul,[b'x';128]);
    }
    #[test] fn native_formatter_trampoline_preserves_prologue_and_tags_only_owned_slots() {
        let _lock=engine::TEST_LOCK.lock().unwrap();
        configure(&Config::default());
        let mut buffer=Box::new([0u8;128]);buffer[..4].copy_from_slice(b"Test");
        let ptr=buffer.as_mut_ptr();
        BASE.store(ptr as u64-gd::SAVE_SLOT_ARRAY-10*gd::SAVE_SLOT_STRIDE-0x0c,SeqCst);
        let mut code=gd::FORMAT_SLOT_TITLE_CODE.to_vec();
        code.extend([0x48,0xb8]);code.extend((ptr as u64).to_le_bytes());
        code.extend([0xc5,0xf8,0x28,0x74,0x24,0x30,0x48,0x83,0xc4,0x48,0x5b,0x5f,0x5e,0x41,0x5e,0xc3]);
        let site=unsafe{crate::win32::VirtualAlloc(std::ptr::null(),4096,0x3000,0x40)} as u64;
        assert_ne!(site,0);
        unsafe{std::ptr::copy_nonoverlapping(code.as_ptr(),site as *mut u8,code.len());}
        assert!(install_at(site));
        let f:unsafe extern "system" fn(u32)->*mut u8=unsafe{std::mem::transmute(site as usize)};
        engine::ENABLED.store(true,SeqCst);engine::OWNED_MASK.store(1<<10,SeqCst);
        assert_eq!(unsafe{f(10)},ptr);assert_eq!(&buffer[..8],b"5 - Test");
        unsafe{f(10)};assert_eq!(&buffer[..8],b"5 - Test");
        buffer.fill(0);buffer[..4].copy_from_slice(b"Test");engine::OWNED_MASK.store(0,SeqCst);
        assert_eq!(unsafe{f(10)},ptr);assert_eq!(&buffer[..5],b"Test\0");
        engine::ENABLED.store(false,SeqCst);BASE.store(0,SeqCst);
    }
}
