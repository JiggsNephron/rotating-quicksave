// unb1nd-fixes by unb1nd (GPL-3.0-or-later). See NOTICE.md.

use crate::log_msg;
use crate::mem::{GameImage, read, read_bytes, text_range};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

const EXPECT: u64 = u64::from_le_bytes(crate::gd::PLAYER_PED_ID_HANDLER_CODE);
const PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];

static HANDLERS: OnceLock<HashMap<u64, u64>> = OnceLock::new();
static GAME_BASE: AtomicU64 = AtomicU64::new(0);
static HOOK_SITE: AtomicU64 = AtomicU64::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static ELECTED_THREAD: AtomicU64 = AtomicU64::new(u64::MAX);
static ELECTED_SEEN: Mutex<Option<Instant>> = Mutex::new(None);
static TICK_COUNT: AtomicU64 = AtomicU64::new(0);

type Job = Box<dyn FnOnce() + Send>;
static QUEUE: Mutex<Vec<Job>> = Mutex::new(Vec::new());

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
    IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
    if OPEN.load(Ordering::SeqCst)
        && BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    {
        crate::guard("scriptthread::on_tick", || {
            if is_elected() {
                TICK_COUNT.fetch_add(1, Ordering::Relaxed);
                let jobs = QUEUE
                    .try_lock()
                    .map(|mut q| std::mem::take(&mut *q))
                    .unwrap_or_default();
                for job in jobs {
                    job();
                }
                crate::patches::on_script_tick();
            }
        });
        BUSY.store(false, Ordering::SeqCst);
    }
    IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
}

fn build_trampoline(back: u64) -> Vec<u8> {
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
    c.extend(PROLOGUE);
    c.extend([0xff, 0x25, 0, 0, 0, 0]);
    c.extend(back.to_le_bytes());
    c
}

pub fn install(img: &GameImage) -> bool {
    GAME_BASE.store(img.base, Ordering::SeqCst);
    let table = HANDLERS.get_or_init(|| scan_natives(img.base));
    let Some(&site) = table.get(&crate::gd::PLAYER_PED_ID) else {
        log_msg!(
            "scriptthread: {} commands found, PLAYER_PED_ID missing",
            table.len()
        );
        return false;
    };
    if crate::hook::install_trampoline(site, EXPECT, 2, build_trampoline) {
        HOOK_SITE.store(site, Ordering::SeqCst);
        OPEN.store(true, Ordering::SeqCst);
        log_msg!(
            "scriptthread: {} commands bound, PLAYER_PED_ID hooked at {site:#x}",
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

pub fn remove() {
    OPEN.store(false, Ordering::SeqCst);
    let site = HOOK_SITE.swap(0, Ordering::SeqCst);
    if site != 0 {
        unsafe { crate::hook::store_code8(site, EXPECT) };
    }
    std::thread::sleep(Duration::from_millis(150));
    while IN_FLIGHT.load(Ordering::SeqCst) != 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Ok(mut q) = QUEUE.lock() {
        q.clear();
    }
}

pub fn is_active() -> bool {
    OPEN.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn bound_count() -> usize {
    HANDLERS.get().map_or(0, HashMap::len)
}

pub fn tick_count() -> u64 {
    TICK_COUNT.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn game_base() -> u64 {
    GAME_BASE.load(Ordering::SeqCst)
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

pub fn v3(p: [f32; 3]) -> [u64; 2] {
    [
        u64::from(p[0].to_bits()) | (u64::from(p[1].to_bits()) << 32),
        u64::from(p[2].to_bits()),
    ]
}

pub fn to_v3(r: &[u64]) -> [f32; 3] {
    [
        f32::from_bits(r[0] as u32),
        f32::from_bits((r[0] >> 32) as u32),
        f32::from_bits(r[1] as u32),
    ]
}

pub fn native_bool(id: u64, args: &[u64]) -> bool {
    native(id, args).is_some_and(|r| (r[0] & 0xff) != 0)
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

#[allow(dead_code)]
pub fn has_native(id: u64) -> bool {
    HANDLERS.get().is_some_and(|h| h.contains_key(&id))
}

#[allow(dead_code)]
pub fn call<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if !OPEN.load(Ordering::SeqCst) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    if let Ok(mut q) = QUEUE.lock() {
        q.push(Box::new(move || {
            let _ = tx.send(f());
        }));
    } else {
        return None;
    }
    rx.recv_timeout(Duration::from_secs(3)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::{FreeLibrary, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
    use std::os::windows::ffi::OsStrExt;

    #[test]
    #[ignore = "requires UNB1ND_TEST_IMAGE; scans the PE without executing it"]
    fn scans_natives_when_env_set() {
        let Some(exe) = std::env::var_os("UNB1ND_TEST_IMAGE") else {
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
        assert!(!h.is_null(), "failed to map UNB1ND_TEST_IMAGE");
        let base = (h as u64) & !3;
        let map = scan_natives(base);
        assert!(
            map.len() > 2000,
            "expected thousands of command handlers, got {}",
            map.len()
        );
        let &site = map
            .get(&crate::gd::PLAYER_PED_ID)
            .expect("PLAYER_PED_ID handler must be discovered");
        assert_eq!(
            read::<u64>(site),
            Some(EXPECT),
            "PLAYER_PED_ID prologue must match verified 1.0.2.1 bytes"
        );
        assert!(map.contains_key(&crate::gd::GET_ID_OF_THIS_THREAD));
        assert!(map.contains_key(&crate::gd::CLEAR_OVERRIDE_WEATHER));
        assert!(map.contains_key(&crate::gd::CLEAR_WEATHER_TYPE_PERSIST));
        assert!(map.contains_key(&crate::gd::SET_WEATHER_TYPE_FROZEN));
        assert!(map.contains_key(&crate::gd::PAUSE_CLOCK));
        assert!(map.contains_key(&crate::gd::GET_CLOCK_HOURS));
        assert!(map.contains_key(&crate::gd::GET_CLOCK_MINUTES));
        assert!(map.contains_key(&crate::gd::RESET_MS_PER_GAME_MINUTE));
        assert!(map.contains_key(&crate::gd::IS_CUTSCENE_PLAYING));
        assert!(map.contains_key(&crate::gd::IS_PED_DEAD_OR_DYING));
        assert!(map.contains_key(&crate::gd::IS_ENTITY_VISIBLE));
        assert!(map.contains_key(&crate::gd::SET_ENTITY_VISIBLE));
        assert!(map.contains_key(&crate::gd::GET_ENTITY_COORDS));
        assert!(map.contains_key(&crate::gd::SET_ENTITY_COORDS));
        assert!(map.contains_key(&crate::gd::CLEAR_PLAYER_WANTED_LEVEL));
        assert!(map.contains_key(&crate::gd::CLEAR_GAMEPLAY_CAM_SCRIPT_STATE));
        assert!(map.contains_key(&crate::gd::SET_GAMEPLAY_CAM_BASE_VIEW_MODE));
        assert!(map.contains_key(&crate::gd::FREEZE_ENTITY_POSITION));
        assert!(map.contains_key(&crate::gd::SET_ENTITY_COLLISION));
        assert!(map.contains_key(&crate::gd::CLEAR_PED_TASKS));
        assert!(map.contains_key(&crate::gd::ARE_WITNESSES_ACTIVE));
        assert!(map.contains_key(&crate::gd::_ARE_ANY_LAW_PEDS_AWARE_OF_PED));
        assert!(map.contains_key(&crate::gd::_GET_IS_PED_SPOTTED_BY_LAW));
        assert!(map.contains_key(&crate::gd::_GET_NUM_LAW_PURSUERS));
        assert!(map.contains_key(&crate::gd::_GET_TIME_SINCE_LAST_SEEN_BY_LAW));
        assert!(map.contains_key(&crate::gd::IS_LAW_INCIDENT_ACTIVE));
        assert!(map.contains_key(&crate::gd::_END_LAW_RESPONSE_FOR_PED));
        assert!(map.contains_key(&crate::gd::_ABSOLVE_PED_CRIMES));
        assert!(map.contains_key(&crate::gd::_ABSOLVE_PED_RECOGNITION));
        assert!(map.contains_key(&crate::gd::_CLEAR_PED_LAW_JURISDICTION));
        assert!(map.contains_key(&crate::gd::_GET_LAW_PED_THAT_LAST_SAW_PED));
        assert!(map.contains_key(&crate::gd::RESET_WANTED_LEVEL_DIFFICULTY));
        assert!(map.contains_key(&crate::gd::_INITIATE_SCREEN_FADE_OUT));
        assert!(map.contains_key(&crate::gd::_REVOKE_SCREEN_FADE_OUT));
        assert!(map.contains_key(&crate::gd::_GET_PLAYER_CHARACTER_SWAP_ACTIVE));
        assert!(map.contains_key(&crate::gd::_SET_PED_SWAP_ACTIVE));
        assert!(map.contains_key(&crate::gd::_IS_PED_MOBILE_PHONE_ACTIVE));
        assert!(map.contains_key(&crate::gd::_IS_CELL_CAM_ACTIVE_FOR_PED));
        assert!(map.contains_key(&crate::gd::_EXIT_CELL_CAM_FOR_PED));
        assert!(map.contains_key(&crate::gd::_CLEAR_MOBILE_PHONE_FILTER_FOR_PED));
        assert!(map.contains_key(&crate::gd::_IS_AUTO_SAVE_PENDING));
        assert!(map.contains_key(&crate::gd::_IS_AUTOSAVE_QUEUED));
        assert!(map.contains_key(&crate::gd::_REQUEST_AUTO_SAVE));
        assert!(map.contains_key(&crate::gd::SET_STUNT_JUMPS_CAN_TRIGGER));
        assert!(map.contains_key(&crate::gd::IS_STUNT_JUMP_IN_PROGRESS));
        assert!(map.contains_key(&crate::gd::_CLEAR_ACTIVE_STUNT_JUMP));
        assert!(map.contains_key(&crate::gd::OVERRIDE_LODSCALE_THIS_FRAME));
        assert!(map.contains_key(&crate::gd::GET_VEHICLE_PED_IS_USING));
        assert!(map.contains_key(&crate::gd::_SET_VEHICLE_DEFORMATION_SCALE));
        assert!(map.contains_key(&crate::gd::GET_ENTITY_SPEED));
        assert!(map.contains_key(&crate::gd::GET_FRAME_COUNT));
        assert!(map.contains_key(&crate::gd::GET_FRAME_TIME));
        assert!(map.contains_key(&crate::gd::IS_LOAD_SCENE_ACTIVE));
        assert!(map.contains_key(&crate::gd::IS_LOAD_SCENE_LOADED));
        assert!(map.contains_key(&crate::gd::CLEAR_HD_AREA));
        assert!(map.contains_key(&crate::gd::LOAD_SCENE_STOP));
        assert!(map.contains_key(&crate::gd::_IS_FOCUS_SET));
        assert!(map.contains_key(&crate::gd::_CLEAR_OVERRIDE_HIGH_SPEED_STREAMING));
        assert!(map.contains_key(&crate::gd::_CLEAR_PED_MAX_MOVE_BLEND_RATIO));
        assert!(map.contains_key(&crate::gd::SET_PED_MIN_MOVE_BLEND_RATIO));
        assert!(map.contains_key(&crate::gd::_CLEAR_PED_MIN_MOVE_BLEND_RATIO));
        assert!(map.contains_key(&crate::gd::_SET_ENTITY_RADIO_VOLUME));
        assert!(map.contains_key(&crate::gd::_SET_VIEW_MODE_FIRST_PERSON));
        assert!(map.contains_key(&crate::gd::SET_PLAYER_CONTROL));
        assert!(map.contains_key(&crate::gd::DISABLE_PLAYER_FIRING));
        assert!(map.contains_key(&crate::gd::CLEAR_AREA));
        assert!(map.contains_key(&crate::gd::CLEAR_AREA_OF_PEDS));
        assert!(map.contains_key(&crate::gd::_IS_SAVE_IN_PROGRESS));
        assert!(map.contains_key(&crate::gd::_SAVEGAME_IS_LOAD_PENDING));
        assert!(map.contains_key(&crate::gd::GET_ENTITY_HEADING));
        assert!(map.contains_key(&crate::gd::SET_ENTITY_HEADING));
        assert!(map.contains_key(&crate::gd::_RESET_GAMEPLAY_CAM_HEADING));
        assert!(map.contains_key(&crate::gd::IS_SCREEN_FADED_IN));
        assert!(map.contains_key(&crate::gd::IS_SCREEN_FADING_IN));
        assert!(map.contains_key(&crate::gd::LOAD_SCENE_START_SPHERE));
        assert!(map.contains_key(&crate::gd::GET_ENTITY_MODEL));
        assert!(map.contains_key(&crate::gd::GET_PLAYERS_LAST_VEHICLE));
        assert!(map.contains_key(&crate::gd::_GET_LAST_VEHICLE_PED_WAS_USING));
        assert!(map.contains_key(&crate::gd::GET_CLOSEST_VEHICLE));
        assert!(map.contains_key(&crate::gd::_GET_DRIVER_SEAT_INDEX));
        assert!(map.contains_key(&crate::gd::SET_PED_INTO_VEHICLE));
        assert!(map.contains_key(&crate::gd::SET_VEHICLE_FORWARD_SPEED));
        assert!(map.contains_key(&crate::gd::SET_VEHICLE_ON_GROUND_PROPERLY));
        assert!(map.contains_key(&crate::gd::CLEAR_PED_TASKS_IMMEDIATELY));
        assert!(map.contains_key(&crate::gd::GET_CLOCK_SECONDS));
        assert!(map.contains_key(&crate::gd::GET_PREV_WEATHER_TYPE_HASH_NAME));
        assert!(map.contains_key(&crate::gd::GET_ENTITY_ROTATION));
        assert!(map.contains_key(&crate::gd::SET_ENTITY_ROTATION));
        assert!(map.contains_key(&crate::gd::GET_IS_VEHICLE_ENGINE_RUNNING));
        assert!(map.contains_key(&crate::gd::GET_PED_IN_VEHICLE_SEAT));
        assert!(map.contains_key(&crate::gd::GET_VEHICLE_DIRT_LEVEL));
        assert!(map.contains_key(&crate::gd::SET_VEHICLE_DIRT_LEVEL));
        assert!(map.contains_key(&crate::gd::GET_VEHICLE_ENGINE_HEALTH));
        assert!(map.contains_key(&crate::gd::SET_VEHICLE_ENGINE_HEALTH));
        assert!(map.contains_key(&crate::gd::_GET_PLAYER_RADIO_STATION_HASH));
        assert!(map.contains_key(&crate::gd::_CHANGE_ENTITY_RADIO_STATION));
        assert!(map.contains_key(&crate::gd::GET_GAMEPLAY_CAM_RELATIVE_HEADING));
        assert!(map.contains_key(&crate::gd::GET_GAMEPLAY_CAM_RELATIVE_PITCH));
        assert!(map.contains_key(&crate::gd::_CAM_SET_GAMEPLAY_RELATIVE_HEADING_AND_PITCH));
        assert!(map.contains_key(&crate::gd::IS_VEHICLE_STOLEN));
        assert!(map.contains_key(&crate::gd::IS_VEHICLE_ALARM_ACTIVATED));
        assert!(map.contains_key(&crate::gd::REMOVE_PED_FROM_GROUP));
        assert!(map.contains_key(&crate::gd::_BUDDY_REMOVE_PED));
        assert!(map.contains_key(&crate::gd::_CLEAR_BUDDY_BLIP));
        assert!(map.contains_key(&crate::gd::_ARE_BOTH_PEDS_IN_SAME_BUDDY_GROUP));
        assert!(map.contains_key(&crate::gd::_SET_ENABLE_BUDDY_MODE));
        assert!(map.contains_key(&crate::gd::GET_CLOSEST_PED));
        let &smf = map
            .get(&crate::gd::SET_MISSION_FLAG)
            .expect("SET_MISSION_FLAG must be discovered");
        let mf_addr = resolve_mission_flag_addr_from_handler(smf)
            .expect("g_MissionFlag address must resolve from SET_MISSION_FLAG");
        assert_eq!(mf_addr - base, 0x09E4_0E38);
        unsafe { FreeLibrary(h) };
    }
}
