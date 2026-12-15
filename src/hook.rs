// unb1nd-fixes by unb1nd (GPL-3.0-or-later). See NOTICE.md.

use crate::log_msg;
use crate::mem::read;
use crate::win32::{
    FlushInstructionCache, GetCurrentProcess, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE,
    VirtualAlloc, VirtualProtect,
};

pub fn alloc_near(target: u64) -> Option<u64> {
    let aligned = target & !0xffff;
    for step in 1..16_000u64 {
        if let Some(addr) = aligned.checked_sub(step * 0x1_0000) {
            let p = unsafe {
                VirtualAlloc(
                    addr as *const _,
                    0x1000,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_EXECUTE_READWRITE,
                )
            };
            if !p.is_null() {
                return Some(p as u64);
            }
        }
        if let Some(addr) = aligned.checked_add(step * 0x1_0000)
            && addr < 0x7fff_ffff_0000
        {
            let p = unsafe {
                VirtualAlloc(
                    addr as *const _,
                    0x1000,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_EXECUTE_READWRITE,
                )
            };
            if !p.is_null() {
                return Some(p as u64);
            }
        }
    }
    None
}

pub unsafe fn store_code8(site: u64, value: u64) -> bool {
    let mut old_prot = 0u32;
    let ok = unsafe {
        VirtualProtect(
            site as *const _,
            8,
            PAGE_EXECUTE_READWRITE,
            &mut old_prot,
        )
    };
    if ok == 0 {
        log_msg!("hook: VirtualProtect failed at {site:#x}");
        return false;
    }
    unsafe {
        std::ptr::write_volatile(site as *mut u64, value);
        FlushInstructionCache(GetCurrentProcess(), site as *const _, 8);
        let mut tmp = 0u32;
        VirtualProtect(site as *const _, 8, old_prot, &mut tmp);
    }
    true
}

pub fn install_trampoline(
    site: u64,
    expect: u64,
    nops: usize,
    build_code: impl FnOnce(u64) -> Vec<u8>,
) -> bool {
    if read::<u64>(site) != Some(expect) {
        log_msg!("hook: byte mismatch at {site:#x}; refusing to patch");
        return false;
    }
    let Some(tramp) = alloc_near(site) else {
        log_msg!("hook: failed to allocate trampoline near {site:#x}");
        return false;
    };
    let back = site + 5 + nops as u64;
    let code = build_code(back);
    if code.len() > 0x1000 {
        log_msg!("hook: trampoline code too large ({} bytes)", code.len());
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), tramp as *mut u8, code.len());
        FlushInstructionCache(GetCurrentProcess(), tramp as *const _, code.len());
    }
    let Ok(rel) = i32::try_from(tramp as i64 - (site as i64 + 5)) else {
        log_msg!("hook: trampoline out of rel32 range at {site:#x}");
        return false;
    };
    let mut patch = expect.to_le_bytes();
    patch[0] = 0xe9;
    patch[1..5].copy_from_slice(&rel.to_le_bytes());
    for k in 0..nops {
        patch[5 + k] = 0x90;
    }
    unsafe { store_code8(site, u64::from_le_bytes(patch)) }
}
