// unb1nd-fixes by unb1nd (GPL-3.0-or-later). See NOTICE.md.

use crate::log_msg;
use crate::mem::{GameImage, read, read_bytes, text_range};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const EXPECT: u64 = u64::from_le_bytes(crate::gd::PLAYER_PED_ID_HANDLER_CODE);
// LMB Native already redirects PLAYER_PED_ID. Keep that route intact and
// use a frequently called script command with the same seven-byte layout.
const GET_ENTITY_COORDS: u64 = 0x6c660bb25792a0f9;
const COORDS_ENTRY: [u8; 16] = [
    0x56,0x57,0x53,0x48,0x83,0xec,0x40,0x83,0x79,0x10,0x00,0x48,0x89,0xce,0x78,0x4f,
];

fn tick_site(img: &GameImage, table: &HashMap<u64,u64>) -> Option<(u64,u64,&'static str)> {
    let &ped = table.get(&crate::gd::PLAYER_PED_ID)?;
    if !img.lmb_native {
        return Some((ped, EXPECT, "PLAYER_PED_ID"));
    }
    let &site = table.get(&GET_ENTITY_COORDS)?;
    if ped != img.base + 0x4504480 || site != img.base + 0x3c09d00
        || read::<[u8; 8]>(ped)? != [0xe9,0xdb,0x34,0xbf,0x06,0xec,0x30,0x83]
        || read::<[u8; 16]>(site)? != COORDS_ENTRY {
        return None;
    }
    Some((site,u64::from_le_bytes(COORDS_ENTRY[..8].try_into().ok()?),"GET_ENTITY_COORDS"))
}

static HANDLERS: OnceLock<HashMap<u64, u64>> = OnceLock::new();
static OPEN: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static ELECTED_THREAD: AtomicU64 = AtomicU64::new(u64::MAX);
static ELECTED_SEEN: Mutex<Option<Instant>> = Mutex::new(None);
static TICK_COUNT: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct NativeCtx {
    args: *mut u64,
    ret: *mut u64,
    argc: i32,
    retc: i32,
}

pub fn scan_natives(base: u64) -> HashMap<u64, u64> {
    let mut ids: HashMap<u64, u64> = HashMap::new();
    let mut dups = HashSet::new();
    let Some((t0, t1)) = text_range(base) else {
        return ids;
    };
    let Some(pe) = read::<u32>(base + 0x3c).map(u64::from) else {
        return ids;
    };
    let Some(pdata_rva) = read::<u32>(base + pe + 24 + 112 + 24) else {
        return ids;
    };
    let Some(pdata_size) = read::<u32>(base + pe + 24 + 112 + 28) else {
        return ids;
    };
    let Some(table) = read_bytes(base + u64::from(pdata_rva), pdata_size as usize) else {
        return ids;
    };

    for entry in table.chunks_exact(12) {
        let begin = base + u64::from(u32::from_le_bytes(entry[0..4].try_into().unwrap()));
        let end = base + u64::from(u32::from_le_bytes(entry[4..8].try_into().unwrap()));
        if begin < t0 || end > t1 || end.saturating_sub(begin) < 0x10 {
            continue;
        }
        let Some(func) = read_bytes(begin, (end - begin).min(0x50) as usize) else {
            continue;
        };
        let Some(pos) = func.windows(4).position(|w| w == [0x83, 0x79, 0x10, 0x00]) else {
            continue;
        };
        let mut target = None;
        for k in (pos + 4)..(pos + 16).min(func.len().saturating_sub(6)) {
            if func[k] == 0x78 {
                target = Some((begin + k as u64 + 2).wrapping_add(func[k + 1] as i8 as i64 as u64));
                break;
            }
            if func[k] == 0x0f && func[k + 1] == 0x88 {
                let rel = i32::from_le_bytes(func[k + 2..k + 6].try_into().unwrap());
                target = Some((begin + k as u64 + 6).wrapping_add(rel as i64 as u64));
                break;
            }
        }
        let Some(t) = target.filter(|&t| t >= t0 && t + 24 <= t1) else {
            continue;
        };
        let Some(code) = read_bytes(t, 24) else {
            continue;
        };
        if let Some(k) = (0..14).find(|&k| {
            (code[k] == 0x48 || code[k] == 0x49) && (0xb8..=0xbf).contains(&code[k + 1])
        }) {
            let id = u64::from_le_bytes(code[k + 2..k + 10].try_into().unwrap());
            if ids.insert(id, begin).is_some() {
                dups.insert(id);
            }
        }
    }

    for dup in dups {
        ids.remove(&dup);
    }
    ids
}

fn is_elected() -> bool {
    let Some(id) = native(crate::gd::GET_ID_OF_THIS_THREAD, &[]).map(|r| r[0] as u32 as u64) else {
        return false;
    };
    let Ok(mut seen) = ELECTED_SEEN.try_lock() else {
        return false;
    };
    let now = Instant::now();
    let cur = ELECTED_THREAD.load(Ordering::SeqCst);
    if cur == id || cur == u64::MAX || seen.is_none_or(|t| now - t > Duration::from_secs(1)) {
        if cur != id {
            log_msg!("scriptthread: elected script thread {id}");
        }
        ELECTED_THREAD.store(id, Ordering::SeqCst);
        *seen = Some(now);
        return true;
    }
    false
}

extern "system" fn on_tick() {
    if OPEN.load(Ordering::SeqCst)
        && BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    {
        crate::guard("scriptthread::on_tick", || {
            if is_elected() {
                TICK_COUNT.fetch_add(1, Ordering::Relaxed);
                crate::engine::on_script_tick();
            }
        });
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn build_trampoline(back: u64, expected: u64) -> Vec<u8> {
    let mut c = vec![
        0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53,
    ];
    c.extend([0x48, 0x83, 0xec, 0x60]);
    for n in 0..6u8 {
        c.extend([0xf3, 0x0f, 0x7f, 0x44 | (n << 3), 0x24, n * 0x10]);
    }
    c.extend([0x48, 0x83, 0xec, 0x20]);
    c.extend([0x48, 0xb8]);
    c.extend((on_tick as extern "system" fn() as usize as u64).to_le_bytes());
    c.extend([0xff, 0xd0]);
    c.extend([0x48, 0x83, 0xc4, 0x20]);
    for n in 0..6u8 {
        c.extend([0xf3, 0x0f, 0x6f, 0x44 | (n << 3), 0x24, n * 0x10]);
    }
    c.extend([0x48, 0x83, 0xc4, 0x60]);
    c.extend([
        0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x5a, 0x59, 0x58,
    ]);
    c.extend_from_slice(&expected.to_le_bytes()[..7]);
    c.extend([0xff, 0x25, 0, 0, 0, 0]);
    c.extend(back.to_le_bytes());
    c
}

pub fn install(img: &GameImage) -> bool {
    let table = HANDLERS.get_or_init(|| scan_natives(img.base));
    let Some((site, expected, command)) = tick_site(img, table) else {
        log_msg!(
            "scriptthread: {} commands found, script callback unavailable or changed",
            table.len()
        );
        return false;
    };
    if crate::hook::install_trampoline(site, expected, 2, |back| build_trampoline(back,expected)) {
        OPEN.store(true, Ordering::SeqCst);
        log_msg!(
            "scriptthread: {} commands bound, {command} hooked at {site:#x}",
            table.len()
        );
        true
    } else {
        log_msg!(
            "scriptthread: {} commands found, hook installation failed",
            table.len()
        );
        false
    }
}

pub fn tick_count() -> u64 {
    TICK_COUNT.load(Ordering::Relaxed)
}

pub fn native(id: u64, args: &[u64]) -> Option<[u64; 4]> {
    let &handler = HANDLERS.get()?.get(&id)?;
    let mut a = [0u64; 32];
    if args.len() > a.len() {
        return None;
    }
    a[..args.len()].copy_from_slice(args);
    let mut ret = [0u64; 16];
    let mut ctx = NativeCtx {
        args: a.as_mut_ptr(),
        ret: ret.as_mut_ptr(),
        argc: args.len() as i32,
        retc: 4,
    };
    let func: unsafe extern "system" fn(*mut NativeCtx) = unsafe { std::mem::transmute(handler) };
    unsafe { func(&mut ctx) };
    Some([ret[0], ret[1], ret[2], ret[3]])
}

pub fn handler_addr(id: u64) -> Option<u64> {
    HANDLERS.get()?.get(&id).copied()
}

/// Resolves the engine's live `g_MissionFlag` byte address dynamically by following
/// the verified `MISC::SET_MISSION_FLAG` native handler (`call rel32` -> `cmp [rip+disp32], cl`).
pub fn resolve_mission_flag_addr_from_handler(handler: u64) -> Option<u64> {
    let stub = read_bytes(handler, 0x38)?;
    let call_off = stub.windows(5).enumerate().find_map(|(i, w)| {
        // Expect `setne cl` (0F 95 C1) right before `call rel32` (E8 ..)
        (i >= 3 && w[0] == 0xE8 && stub[i - 3..i] == [0x0F, 0x95, 0xC1]).then_some(i)
    })?;
    let rel = i32::from_le_bytes(stub[call_off + 1..call_off + 5].try_into().ok()?);
    let impl_addr = (handler + call_off as u64 + 5).wrapping_add(rel as i64 as u64);
    let body = read_bytes(impl_addr, 16)?;
    // Expect `cmp byte ptr [rip + disp32], cl` (38 0D <disp32>)
    if body[0] != 0x38 || body[1] != 0x0D {
        return None;
    }
    let disp = i32::from_le_bytes(body[2..6].try_into().ok()?);
    Some((impl_addr + 6).wrapping_add(disp as i64 as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::{FreeLibrary, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
    use std::os::windows::ffi::OsStrExt;

    #[test]
    #[ignore = "requires QUICKSAVE_TEST_IMAGE; scans the PE without executing it"]
    fn scans_natives_when_env_set() {
        let Some(exe) = std::env::var_os("QUICKSAVE_TEST_IMAGE") else {
            return;
        };
        let wide: Vec<u16> = exe.encode_wide().chain([0]).collect();
        let h = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_AS_IMAGE_RESOURCE,
            )
        };
        assert!(!h.is_null(), "failed to map QUICKSAVE_TEST_IMAGE");
        let base = (h as u64) & !3;
        let map = scan_natives(base);
        assert!(
            map.len() > 2000,
            "expected thousands of command handlers, got {}",
            map.len()
        );
        let img = crate::mem::matches_supported_build(base).unwrap();
        let (site,expected,_) = tick_site(&img,&map).expect("verified script callback");
        assert_eq!(
            read::<u64>(site),
            Some(expected),
            "script callback must match verified 1.0.2.1 bytes"
        );
        for &id in crate::gd::REQUIRED_NATIVES {
            assert!(map.contains_key(&id), "required native {id:#x} must be discovered");
        }
        let &smf = map
            .get(&crate::gd::SET_MISSION_FLAG)
            .expect("SET_MISSION_FLAG must be discovered");
        let mf_addr = resolve_mission_flag_addr_from_handler(smf)
            .expect("g_MissionFlag address must resolve from SET_MISSION_FLAG");
        assert_eq!(mf_addr - base, 0x09E4_0E38);
        unsafe { FreeLibrary(h) };
    }
}
