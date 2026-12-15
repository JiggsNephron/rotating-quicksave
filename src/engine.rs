//! Only the script-thread callback calls game code. Worker handles keys and disk IO.
use crate::{gd, hook, log_msg, mem::{self,GameImage}, scriptthread as st};
use std::sync::{Mutex, atomic::{AtomicBool,AtomicI32,AtomicU32,AtomicU64,AtomicU8,Ordering::*}};
use std::time::Instant;
pub const IDLE:u8=0;
pub const READY:u8=1;
pub const QUEUED:u8=2;
pub const DISPATCHED:u8=3;
pub const FAILED:u8=4;
pub static STATUS:AtomicU8=AtomicU8::new(IDLE);
pub static SLOT:AtomicI32=AtomicI32::new(-1);
pub static CLAIMED:AtomicU32=AtomicU32::new(0);
pub static OWNED_MASK:AtomicU32=AtomicU32::new(0);
pub static RECYCLE_MANUAL:AtomicBool=AtomicBool::new(true);
pub static PROTECT_EXISTING:AtomicBool=AtomicBool::new(true);
pub static POOL_MASK:AtomicU32=AtomicU32::new(0);
#[cfg(test)] pub static TEST_LOCK:Mutex<()>=Mutex::new(());
pub static FOREGROUND:AtomicBool=AtomicBool::new(false);
pub static PLAY_MS:AtomicU64=AtomicU64::new(0);
pub static ENABLED:AtomicBool=AtomicBool::new(false);
static BASE:AtomicU64=AtomicU64::new(0);
static ORIGINAL:AtomicU64=AtomicU64::new(0);
static NEGATIVE_TARGET:AtomicI32=AtomicI32::new(-1);
static MISSION:AtomicU64=AtomicU64::new(0);
static CLOCK:Mutex<Option<Instant>>=Mutex::new(None);
static REASON:Mutex<String>=Mutex::new(String::new());

fn jump(code:&mut Vec<u8>,target:u64) { code.extend([0xff,0x25,0,0,0,0]); code.extend(target.to_le_bytes()); }
unsafe extern "system" fn begin(mut slot:i32,kind:i32) {
    if slot>=0 && slot<15 {
        // Only already-owned slots may remain part of the recycling pool.
        // An ordinary manual save into any unowned slot always stays protected.
        let reserved=!PROTECT_EXISTING.load(Acquire) && POOL_MASK.load(Acquire)&(1<<slot)!=0;
        if !reserved && (!RECYCLE_MANUAL.load(Acquire) || OWNED_MASK.load(Acquire)&(1<<slot)==0) {
            CLAIMED.fetch_or(1<<slot,AcqRel);
        }
        if STATUS.load(Acquire)!=IDLE && SLOT.load(Acquire)==slot {
            NEGATIVE_TARGET.store(-1,Release); STATUS.store(FAILED,Release);
        }
    } else if slot<0 {
        let target=NEGATIVE_TARGET.swap(-1,AcqRel);
        if ENABLED.load(Acquire) && (0..15).contains(&target)
            && STATUS.load(Acquire)==QUEUED
            && CLAIMED.load(Acquire)&(1<<target)==0 {
            slot=target; STATUS.store(DISPATCHED,Release);
        }
    }
    let original=ORIGINAL.load(Acquire);
    if original!=0 {
        let f:unsafe extern "system" fn(i32,i32)=unsafe{std::mem::transmute(original as usize)};
        unsafe{f(slot,kind)};
    }
}
pub fn prepare(img:&GameImage)->bool {
    BASE.store(img.base,Release);
    // Validate the unmodified request and inner function as well as the hook target.
    for (rva,bytes) in [(gd::STORY_AUTOSAVE_REQ,&gd::STORY_AUTOSAVE_REQ_CODE[..]),
                       (gd::BEGIN_SAVE_INNER,&gd::BEGIN_SAVE_INNER_CODE[..]),
                       (gd::BEGIN_SAVE_WRAPPER,&gd::BEGIN_SAVE_WRAPPER_CODE[..])] {
        if mem::read_bytes(img.base+rva,bytes.len()).as_deref()!=Some(bytes) {
            log_msg!("Disabled: save function mismatch at {rva:#x}; unsupported build or conflicting mod"); return false;
        }
    }
    let site=img.base+gd::BEGIN_SAVE_WRAPPER;
    let expect=u64::from_le_bytes(gd::BEGIN_SAVE_WRAPPER_CODE[..8].try_into().unwrap());
    // First 8 bytes are four whole, non-relative instructions (push/push/sub/test).
    // A near stub jumps to our observer; a second stub runs those original bytes.
    let Some(stub)=hook::alloc_near(site) else{return false};
    let mut code=Vec::new(); jump(&mut code,begin as *const () as u64);
    ORIGINAL.store(stub+14,Release); code.extend(expect.to_le_bytes()); jump(&mut code,site+8);
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(),stub as *mut u8,code.len());
        crate::win32::FlushInstructionCache(crate::win32::GetCurrentProcess(),stub as *const _,code.len());
    }
    let Ok(rel)=i32::try_from(stub as i64-(site as i64+5)) else{return false};
    let mut patch=[0x90;8]; patch[0]=0xe9; patch[1..5].copy_from_slice(&rel.to_le_bytes());
    if !unsafe{hook::store_code8(site,u64::from_le_bytes(patch))} {return false;}
    log_msg!("Save observer installed; vanilla requests retain the original routine"); true
}
fn flag(id:u64,args:&[u64])->Result<bool,String> {
    st::native(id,args).map(|r|r[0]!=0).ok_or(format!("missing native {id:#x}"))
}
fn check()->Result<(),String> {
    let base=BASE.load(Acquire);
    if !FOREGROUND.load(Acquire) {return Err("game is not foreground".into());}
    let mission=MISSION.load(Acquire);
    if mission==0 {return Err("mission flag unresolved; refusing to guess".into());}
    match mem::read::<u8>(mission) {
        Some(0)=>{}, Some(_)=>return Err("mission active".into()), None=>return Err("mission flag unreadable".into()),
    }
    for (offset,label) in [(gd::SAVE_STATE_ACTIVE,"save state"),(gd::SAVE_OP_CODE,"save operation"),(gd::LOAD_STATE_ACTIVE,"loading")] {
        match mem::read::<u32>(base+offset) { Some(0)=>{}, value=>return Err(format!("{label} busy/unreadable ({value:?})")) }
    }
    let pause=st::native(gd::_GET_PAUSE_STATE_FLAGS,&[]).ok_or("pause flags unavailable")?[0];
    if pause!=0 {return Err(format!("pause flags {pause:#x}"));}
    for (id,label) in [(gd::IS_CUTSCENE_PLAYING,"cutscene"),(gd::IS_SCREEN_FADED_OUT,"screen faded out"),
        (gd::IS_SCREEN_FADING_IN,"screen fading in"),(gd::IS_LOAD_SCENE_ACTIVE,"scene loading"),
        (gd::_SAVEGAME_IS_LOAD_PENDING,"load pending"),(gd::_IS_SAVE_IN_PROGRESS,"save in progress"),
        (gd::_IS_AUTO_SAVE_PENDING,"vanilla autosave pending"),(gd::_IS_AUTOSAVE_QUEUED,"vanilla autosave queued")] {
        if flag(id,&[])? {return Err(label.into());}
    }
    let p=st::native(gd::PLAYER_PED_ID,&[]).ok_or("player unavailable")?;
    if (p[0]==0 && p[1]==0) || flag(gd::IS_PED_DEAD_OR_DYING,&[p[0],p[1],1])? {return Err("player absent/dead".into());}
    Ok(())
}
pub fn on_script_tick() {
    if !ENABLED.load(Acquire) {return;}
    let now=Instant::now();
    let Ok(mut clock)=CLOCK.try_lock() else{return};
    let previous=*clock;
    if previous.is_some_and(|p|now.duration_since(p).as_millis()<100) {return;}
    *clock=Some(now); drop(clock);
    if MISSION.load(Relaxed)==0 {
        if let Some(addr)=st::handler_addr(gd::SET_MISSION_FLAG).and_then(st::resolve_mission_flag_addr_from_handler) {
            MISSION.store(addr,Release); log_msg!("Resolved mission flag at {addr:#x}");
        }
    }
    // Do not count suspension/loading stalls as play time, or undercount ordinary frames.
    let dt=previous.map(|p|now.duration_since(p)).unwrap_or_default();
    let mut check=check();
    if check.is_ok() && STATUS.load(Acquire)==READY {
        let can_queue:unsafe extern "system" fn()->u8=unsafe{std::mem::transmute((BASE.load(Acquire)+gd::STORY_AUTOSAVE_CAN_QUEUE) as usize)};
        if unsafe{can_queue()}==0 {check=Err("title readiness check refused a save".into());}
    }
    if check.is_ok() && dt.as_secs_f64()<2.0 {PLAY_MS.fetch_add(dt.as_millis() as u64,Relaxed);}
    if STATUS.load(Acquire)!=READY {return;}
    if let Err(reason)=check {
        if let Ok(mut prev)=REASON.try_lock() {if *prev!=reason {log_msg!("Save waiting: {reason}"); *prev=reason;}}
        return;
    }
    let target=SLOT.load(Acquire);
    if !(0..15).contains(&target) {STATUS.store(FAILED,Release);return;}
    // Atomically claim the request so worker expiry cannot race the game call.
    if STATUS.compare_exchange(READY,QUEUED,AcqRel,Acquire).is_err() {return;}
    // Last defence against a manual write between worker selection and this tick.
    if CLAIMED.load(Acquire)&(1<<target)!=0 {STATUS.store(FAILED,Release);return;}
    let base=BASE.load(Acquire);
    let f:unsafe extern "system" fn()->u8=unsafe{std::mem::transmute((base+gd::STORY_AUTOSAVE_REQ) as usize)};
    NEGATIVE_TARGET.store(target,Release);
    if unsafe{f()}==0 {NEGATIVE_TARGET.store(-1,Release);STATUS.store(FAILED,Release);}
}
pub fn stop() {
    ENABLED.store(false,Release); NEGATIVE_TARGET.store(-1,Release); SLOT.store(-1,Release);
}
pub fn cancel_ready()->bool {
    STATUS.compare_exchange(READY,IDLE,AcqRel,Acquire).is_ok()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotMetadata { Empty, NonEmpty, Unavailable }
fn classify_metadata(bytes:Option<&[u8]>)->SlotMetadata {
    match bytes {
        Some(b) if b.len()==gd::SAVE_SLOT_STRIDE as usize => {
            if b.iter().all(|v|*v==0) {SlotMetadata::Empty} else {SlotMetadata::NonEmpty}
        },
        _=>SlotMetadata::Unavailable,
    }
}
pub fn slot_metadata(slot:u8)->SlotMetadata {
    if slot>=15 {return SlotMetadata::Unavailable;}
    let addr=BASE.load(Acquire)+gd::SAVE_SLOT_ARRAY+u64::from(slot)*gd::SAVE_SLOT_STRIDE;
    // Read-only observation of the running 1.0.2.1 title confirmed that empty
    // records are ALL ZERO. The inherited +0xC4 "empty flag" is also zero in
    // occupied records; it is not an occupancy discriminator. +0x8C contains
    // display/date text, not the claimed container filename. Use neither field.
    classify_metadata(mem::read_bytes(addr,gd::SAVE_SLOT_STRIDE as usize).as_deref())
}

#[cfg(test)] mod tests {
    use super::*;
    static OBSERVED:AtomicI32=AtomicI32::new(-99);
    #[test] fn zeroed_empty_records_are_not_protected_by_the_old_flag_check() {
        let empty=vec![0;gd::SAVE_SLOT_STRIDE as usize];
        assert_eq!(empty[gd::SAVE_SLOT_EMPTY_OFF as usize],0);
        assert_eq!(classify_metadata(Some(&empty)),SlotMetadata::Empty);
        let mut occupied=empty.clone(); occupied[0x8c]=b'1';
        assert_eq!(occupied[gd::SAVE_SLOT_EMPTY_OFF as usize],0);
        assert_eq!(classify_metadata(Some(&occupied)),SlotMetadata::NonEmpty);
        assert_eq!(classify_metadata(None),SlotMetadata::Unavailable);
        assert_eq!(classify_metadata(Some(&empty[..4])),SlotMetadata::Unavailable);
    }
    unsafe extern "system" fn original(slot:i32,_:i32) {OBSERVED.store(slot,SeqCst);}
    #[test] fn observer_preserves_vanilla_and_revokes_manual_overlaps() {
        let _lock=TEST_LOCK.lock().unwrap();
        ORIGINAL.store(original as *const () as u64,SeqCst);
        RECYCLE_MANUAL.store(false,SeqCst); OWNED_MASK.store(0,SeqCst);
        ENABLED.store(true,SeqCst); CLAIMED.store(0,SeqCst);
        STATUS.store(IDLE,SeqCst); NEGATIVE_TARGET.store(-1,SeqCst);
        unsafe{begin(-1,0)}; assert_eq!(OBSERVED.load(SeqCst),-1);
        SLOT.store(10,SeqCst); STATUS.store(QUEUED,SeqCst); NEGATIVE_TARGET.store(10,SeqCst);
        unsafe{begin(-1,0)}; assert_eq!(OBSERVED.load(SeqCst),10);
        assert_eq!(STATUS.load(SeqCst),DISPATCHED); assert_eq!(CLAIMED.load(SeqCst),0);
        SLOT.store(11,SeqCst); STATUS.store(QUEUED,SeqCst); NEGATIVE_TARGET.store(11,SeqCst);
        unsafe{begin(11,0)}; assert_eq!(OBSERVED.load(SeqCst),11);
        assert_eq!(STATUS.load(SeqCst),FAILED); assert_ne!(CLAIMED.load(SeqCst)&(1<<11),0);
        unsafe{begin(-1,0)}; assert_eq!(OBSERVED.load(SeqCst),-1);
        STATUS.store(IDLE,SeqCst); NEGATIVE_TARGET.store(10,SeqCst);
        unsafe{begin(-1,0)}; assert_eq!(OBSERVED.load(SeqCst),-1,"expired request must not redirect a later vanilla save");
        // With recycling enabled a menu overwrite of an owned slot retains it,
        // but writing into an unowned slot still protects that slot.
        STATUS.store(IDLE,SeqCst); CLAIMED.store(0,SeqCst);
        RECYCLE_MANUAL.store(true,SeqCst); OWNED_MASK.store(1<<10,SeqCst);
        unsafe{begin(10,0)}; assert_eq!(CLAIMED.load(SeqCst),0);
        unsafe{begin(12,0)}; assert_eq!(CLAIMED.load(SeqCst),1<<12);
        PROTECT_EXISTING.store(false,SeqCst);POOL_MASK.store(1<<12,SeqCst);CLAIMED.store(0,SeqCst);
        unsafe{begin(12,0)};assert_eq!(CLAIMED.load(SeqCst),0,"explicitly reserved pool permits manual writes to unowned slots");
        unsafe{begin(13,0)};assert_eq!(CLAIMED.load(SeqCst),1<<13,"outside pool remains protected");
        PROTECT_EXISTING.store(true,SeqCst);POOL_MASK.store(0,SeqCst);
        ORIGINAL.store(0,SeqCst); stop(); STATUS.store(IDLE,SeqCst); CLAIMED.store(0,SeqCst); OWNED_MASK.store(0,SeqCst);
    }
}
