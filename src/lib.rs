// GPL-3.0-or-later. Includes unb1nd-fixes bridge and memory helpers; see NOTICE.md.

mod config; mod engine; mod gd; mod hook; mod log; mod mem; mod names; mod pool; mod scriptthread; mod sound; mod startup; mod storage; mod win32;
mod migration;
use std::{ffi::c_void, path::PathBuf, sync::atomic::Ordering::*, time::{Duration,Instant}};
use win32::*;

pub fn guard<R:Default>(where_at:&str,f:impl FnOnce()->R)->R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_|{
        engine::stop(); log_msg!("Disabled after Rust panic in {where_at}; restart required"); R::default()
    })
}
fn module_path(h:HMODULE)->Option<PathBuf> {
    let mut buf=vec![0u16;32768]; let n=unsafe{GetModuleFileNameW(h,buf.as_mut_ptr(),buf.len() as u32)} as usize;
    (n>0 && n<buf.len()).then(||PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}
fn foreground()->bool {
    let mut pid=0; unsafe {GetWindowThreadProcessId(GetForegroundWindow(),&mut pid); pid==GetCurrentProcessId()}
}
fn publish_owned(cfg:&config::Config,owned:&storage::Ownership) {
    let mask=cfg.slots.iter().filter(|s|owned.contains_key(*s)).fold(0u32,|mask,s|mask|(1<<s));
    engine::OWNED_MASK.store(mask,Release);
}
fn assess_slot(snap:&std::io::Result<Option<u64>>,owned:Option<storage::Owned>,metadata:engine::SlotMetadata,claimed:bool)->(storage::Slot,&'static str) {
    if snap.is_err() {return (storage::Slot::Protected,"cannot inspect committed save container");}
    if claimed {return (storage::Slot::Protected,"a manual menu write was observed this session");}
    match snap {
        Ok(None)=>match metadata {
            engine::SlotMetadata::Empty=>(storage::Slot::Empty,"empty on disk and in game metadata"),
            engine::SlotMetadata::NonEmpty=>(storage::Slot::Protected,"no disk container, but game metadata is populated; check active save_directory"),
            engine::SlotMetadata::Unavailable=>(storage::Slot::Protected,"game slot metadata is unreadable"),
        },
        Ok(Some(f))=>match owned {
            Some(r) if r.fingerprint==*f=>(storage::Slot::Ours(r),"verified save owned by this mod"),
            Some(_)=>(storage::Slot::Protected,"disk save changed since this mod last committed it"),
            None=>(storage::Slot::Protected,"existing disk save without this mod's ownership record"),
        },
        Err(_)=>unreachable!(),
    }
}
fn run(dir:PathBuf,hmod:usize) {
    log::init(&dir);
    log_msg!("Startup: initialization on a dedicated 4 MiB worker; minimal DLL notification handler");
    let mut cfg=match config::load(&dir) {Ok(c)=>c,Err(e)=>{log_msg!("Disabled: {e}");return;}};
    let host=module_path(std::ptr::null_mut()).unwrap_or_default();
    let path=match config::save_directory(&cfg.directory,&host) {
        Ok(path)=>path, Err(e)=>{log_msg!("Disabled: {e}");return;}
    };
    log_msg!("Save directory for {}: {}",host.display(),path.display());
    let (root,migration)=match migration::wait(&path,&dir,cfg.automatic_slots,Duration::from_secs(60)) {
        Ok(r)=>r,Err(e)=>{log_msg!("Disabled: save directory {}: {e}",path.display());return;}
    };
    log_msg!("Save provider: {}",root.display());
    let sidecar=migration::state_path(&dir,&root);
    if let Some(history)=migration {
        if let Err(e)=history.install(&sidecar,&root) {
            log_msg!("Disabled: cannot migrate rotating saves: {e}");return;
        }
    }
    let mut owned=match storage::load(&sidecar,&root) {Ok(o)=>o,Err(e)=>{log_msg!("Disabled: ownership state: {e}");return;}};
    let mut seq=owned.values().map(|r|r.sequence).max().unwrap_or(0);
    let previous=owned.clone();
    let recycle=cfg.recycle_manual || !cfg.protect_existing;
    let changed=storage::reconcile(&root,&mut owned,recycle,&mut seq);
    if cfg.automatic_slots {
        let pool_path=sidecar.with_extension("pool");
        let remembered=match pool::load(&pool_path,&root){Ok(p)=>p,Err(e)=>{log_msg!("Disabled: pool state: {e}");return;}};
        let selected=match pool::select(&root,cfg.slot_count,remembered.as_deref(),&owned,&cfg.slots,!cfg.protect_existing) {
            Ok(s)=>s,Err(e)=>{log_msg!("Disabled: pool selection: {e}");return;}
        };
        if let Some(old)=remembered.as_ref() {
            for slot in old {if !selected.contains(slot) {owned.remove(slot);log_msg!("Released slot {} from automatic pool; save file untouched",slot+1);}}
        }
        if remembered.as_ref()!=Some(&selected) {if let Err(e)=pool::store(&pool_path,&root,&selected){log_msg!("Disabled: cannot persist automatic pool: {e}");return;}}
        cfg.slots=selected;
    }
    if !cfg.protect_existing {
        log_msg!("Existing-save protection OFF: saves in the selected pool are recyclable and can be overwritten oldest first");
        for slot in storage::adopt_existing(&root,&cfg.slots,&mut owned,&mut seq) {log_msg!("Adopted existing save in slot {} into rotating pool",slot+1);}
    }
    if owned!=previous {if let Err(e)=storage::store(&sidecar,&root,&owned){log_msg!("Disabled: ownership update failed: {e}");return;}}
    for slot in changed {log_msg!("Retained changed save in rotating slot {} after restart",slot+1);}
    engine::RECYCLE_MANUAL.store(recycle,Release);
    engine::PROTECT_EXISTING.store(cfg.protect_existing,Release);
    engine::POOL_MASK.store(cfg.slots.iter().fold(0u32,|mask,s|mask|(1<<s)),Release);
    publish_owned(&cfg,&owned);
    names::configure(&cfg);
    log_msg!("Config: key=F{}, slots={:?}, autosave={}, interval={} seconds",cfg.key-0x6f,cfg.slots.iter().map(|s|s+1).collect::<Vec<_>>(),cfg.autosave,cfg.interval);
    log_msg!("Pool policy: automatic={}, count={}, protect_existing_saves={}, recycle_manual_overwrites={}, numbered names={}",cfg.automatic_slots,cfg.slots.len(),cfg.protect_existing,recycle,cfg.name_saves);
    log_msg!("Waiting for supported game image. Labels and saving are inactive until Ready.");
    let img=loop {if let Some(img)=mem::find_game(){break img;} std::thread::sleep(Duration::from_secs(1));};
    log_msg!("Matched build {} at {:#x}",gd::BUILD_NAME,img.base);
    // Pin before patching: unloading a DLL with live trampolines would leave dangling code.
    #[link(name="kernel32")] unsafe extern "system" {fn GetModuleHandleExW(flags:u32,name:*const u16,out:*mut HMODULE)->i32;}
    let mut pinned=std::ptr::null_mut();
    if unsafe{GetModuleHandleExW(1|4,hmod as *const u16,&mut pinned)}==0 {log_msg!("Disabled: cannot pin module");return;}
    if !scriptthread::install(&img) || !engine::prepare(&img) {engine::stop();log_msg!("Disabled: hook setup failed; check for conflicting unb1nd or another bridge");return;}
    if cfg.name_saves && !names::install(img.base) {log_msg!("Save naming unavailable: formatter mismatch or hook failure; saving still enabled");}
    engine::ENABLED.store(true,Release);
    log_msg!("Ready. Press F{}. A success beep requires a verified disk commit.",cfg.key-0x6f);
    let mut was_down=false;
    let mut active:Option<(u8,Option<u64>,Instant,&str,Option<(u64,Instant)>)>=None;
    let mut baseline=engine::PLAY_MS.load(Relaxed);
    let mut last_attempt=Instant::now()-Duration::from_secs(60);
    let mut poll=Instant::now(); let mut heartbeat=Instant::now();
    let mut refresh=Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(16));
        if !engine::ENABLED.load(Acquire) {return;}
        let focus=foreground(); engine::FOREGROUND.store(focus,Release);
        let down=unsafe{GetAsyncKeyState(cfg.key)}<0;
        let pressed=down && !was_down && focus; was_down=down;
        if heartbeat.elapsed()>=Duration::from_secs(60) {
            heartbeat=Instant::now(); log_msg!("Heartbeat: script ticks={}, active play={}s, save status={}",scriptthread::tick_count(),engine::PLAY_MS.load(Relaxed)/1000,engine::STATUS.load(Acquire));
        }
        if active.is_none() && (refresh.elapsed()>=Duration::from_secs(1) || pressed) {
            refresh=Instant::now(); let previous=owned.clone();
            let changed=storage::reconcile(&root,&mut owned,recycle,&mut seq);
            if !cfg.protect_existing {for slot in storage::adopt_existing(&root,&cfg.slots,&mut owned,&mut seq){log_msg!("Adopted existing save in slot {} into rotating pool",slot+1);}}
            if owned!=previous {
                if let Err(e)=storage::store(&sidecar,&root,&owned) {engine::stop();log_msg!("Disabled: ownership update failed: {e}");return;}
                publish_owned(&cfg,&owned);
                for slot in changed {log_msg!("Manual/changed save in rotating slot {} retained and marked newest",slot+1);}
                baseline=engine::PLAY_MS.load(Relaxed);
            }
        }
        if let Some((slot,before,start,why,candidate))=active.as_mut() {
            if pressed {log_msg!("Quicksave ignored: previous request still pending");}
            let status=engine::STATUS.load(Acquire);
            if status==engine::READY && start.elapsed()>Duration::from_secs(15) && engine::cancel_ready() {
                log_msg!("{why} expired before queueing; no save made"); active=None; continue;
            }
            if status==engine::FAILED {
                engine::stop(); log_msg!("Disabled: save request declined or manual save intervened. No success reported; restart required.");return;
            }
            if start.elapsed()>Duration::from_secs(45) {
                engine::stop();log_msg!("Disabled: save did not commit within 45 seconds. No success reported; restart required.");return;
            }
            if status==engine::DISPATCHED && poll.elapsed()>=Duration::from_millis(500) {
                poll=Instant::now();
                match storage::snapshot(&root,*slot) {
                    Ok(Some(f)) if Some(f)!=*before => {
                        if let Some((old,since))=candidate {
                            if *old==f && since.elapsed()>=Duration::from_secs(1) {
                                // Any manual write into this slot during our request invalidates ownership.
                                if engine::CLAIMED.load(Acquire)&(1<<*slot)!=0 {engine::stop();log_msg!("Disabled: manual save overlapped request");return;}
                                seq+=1; owned.insert(*slot,storage::Owned{fingerprint:f,sequence:seq});
                                if let Err(e)=storage::store(&sidecar,&root,&owned) {engine::stop();log_msg!("Save reached disk, but ownership write failed: {e}; disabled");return;}
                                publish_owned(&cfg,&owned);
                                log_msg!("SUCCESS: {why} committed to manual slot {} ({})",*slot+1,storage::name(*slot));
                                if cfg.beep {sound::success(&dir);}
                                engine::STATUS.store(engine::IDLE,Release); engine::SLOT.store(-1,Release);
                                baseline=engine::PLAY_MS.load(Relaxed); active=None;continue;
                            } else if *old!=f {*candidate=Some((f,Instant::now()));}
                        } else {*candidate=Some((f,Instant::now()));}
                    }, _=>*candidate=None,
                }
            }
            continue;
        }
        let due=cfg.autosave && engine::PLAY_MS.load(Relaxed).saturating_sub(baseline)>=cfg.interval*1000 && last_attempt.elapsed()>=Duration::from_secs(60);
        if !pressed && !due {continue;}
        last_attempt=Instant::now(); let why=if pressed{"quicksave"}else{"autosave"};
        let claimed=engine::CLAIMED.load(Acquire);
        let mut slots=Vec::new(); let mut snapshots=std::collections::BTreeMap::new();
        for &s in &cfg.slots {
            let snap=storage::snapshot(&root,s);
            if let Err(e)=&snap {log_msg!("Slot {} protected: cannot inspect committed save: {e}",s+1);}
            let (state,reason)=assess_slot(&snap,owned.get(&s).copied(),engine::slot_metadata(s),claimed&(1<<s)!=0);
            if matches!(state,storage::Slot::Protected) {if !recycle {owned.remove(&s);}log_msg!("Slot {} protected: {reason}",s+1);}
            else {log_msg!("Slot {} available: {reason}",s+1);}
            if let Ok(snap)=snap {snapshots.insert(s,snap);}
            slots.push((s,state));
        }
        // Persist revoked ownership even when every selected slot is protected.
        if let Err(e)=storage::store(&sidecar,&root,&owned) {engine::stop();log_msg!("Disabled: cannot persist ownership: {e}");return;}
        publish_owned(&cfg,&owned);
        let Some(slot)=storage::choose(&slots) else {log_msg!("{why} skipped: all selected slots protected or unavailable");continue;};
        engine::SLOT.store(i32::from(slot),Release);
        active=Some((slot,snapshots[&slot],Instant::now(),why,None));
        log_msg!("{why} requested for manual slot {}; waiting for a safe game state",slot+1);
        engine::STATUS.store(engine::READY,Release);
    }
}
#[cfg(test)] mod slot_tests {
    use super::*;
    #[test] fn available_empty_slots_and_owned_rotation_keep_manual_saves_protected() {
        let m=engine::SlotMetadata::Empty;
        assert!(matches!(assess_slot(&Ok(None),None,m,false).0,storage::Slot::Empty));
        assert!(matches!(assess_slot(&Ok(Some(123)),None,m,false).0,storage::Slot::Protected));
        let owned=storage::Owned{fingerprint:123,sequence:1};
        assert!(matches!(assess_slot(&Ok(Some(123)),Some(owned),m,false).0,storage::Slot::Ours(_)));
        assert!(matches!(assess_slot(&Ok(Some(456)),Some(owned),m,false).0,storage::Slot::Protected));
        assert!(matches!(assess_slot(&Ok(Some(123)),Some(owned),m,true).0,storage::Slot::Protected));
        assert!(matches!(assess_slot(&Ok(None),None,engine::SlotMetadata::Unavailable,false).0,storage::Slot::Protected));
        assert!(matches!(assess_slot(&Ok(None),None,engine::SlotMetadata::NonEmpty,false).0,storage::Slot::Protected));
    }
}
#[unsafe(no_mangle)] pub extern "system" fn DllMain(hmod:HMODULE,reason:u32,_:*mut c_void)->i32 {
    if reason==DLL_PROCESS_ATTACH {
        return startup::attach(hmod);
    }
    1
}
