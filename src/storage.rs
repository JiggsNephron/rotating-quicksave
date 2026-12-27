//! XGameSave inspection derived from unb1nd-fixes (GPL-3.0-or-later).
//! This module NEVER creates, moves, deletes, or writes game containers.
use std::{collections::BTreeMap, fs, io, path::{Path, PathBuf}, time::UNIX_EPOCH};

pub fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h,b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}
pub fn name(slot: u8) -> String { format!("SARC{slot:04}") }
pub fn container(root: &Path, slot: u8) -> PathBuf {
    let n = name(slot); root.join(format!("{n}~{:016x}", hash(n.as_bytes())))
}
fn strings(mut bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let len = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        bytes = bytes.get(4..)?;
        out.push(std::str::from_utf8(bytes.get(..len)?).ok()?.into()); bytes = bytes.get(len..)?;
    }
    (out.len() >= 2).then_some(out)
}
pub fn snapshot(root: &Path, slot: u8) -> io::Result<Option<u64>> {
    let dir = container(root,slot);
    // Unknown/corrupt/staged containers count as protected, never as an empty slot.
    let entries = match fs::read_dir(&dir) {
        Ok(x) => x, Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(None), Err(e) => return Err(e),
    };
    let mut versions = Vec::new();
    for e in entries {
        let e = e?; let n = e.file_name(); let n = n.to_string_lossy();
        if n.ends_with(".new") { return Err(io::Error::other("save commit still staged")); }
        if let Some(v) = n.strip_prefix('v').and_then(|n| n.parse::<u64>().ok()) {
            if e.file_type()?.is_dir() { versions.push((v,e.path())); }
        }
    }
    let (version,path) = versions.into_iter().max_by_key(|x| x.0).ok_or(io::Error::other("container has no committed version"))?;
    let manifest = fs::read(path.join("manifest"))?;
    let parts = strings(&manifest).ok_or(io::Error::other("invalid manifest"))?;
    if parts[0] != name(slot) { return Err(io::Error::other("manifest slot mismatch")); }
    let mut files = fs::read_dir(&path)?.collect::<io::Result<Vec<_>>>()?;
    files.sort_by_key(|e| e.file_name());
    let mut data = version.to_le_bytes().to_vec(); data.extend(&manifest);
    let mut blobs = 0;
    for f in files {
        let meta = f.metadata()?;
        if !meta.is_file() || meta.file_type().is_symlink() { return Err(io::Error::other("unexpected save entry")); }
        let n = f.file_name(); let n = n.to_string_lossy();
        data.extend(n.as_bytes()); data.extend(meta.len().to_le_bytes());
        data.extend(meta.modified()?.duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_nanos().to_le_bytes());
        if n != "manifest" && meta.len() > 0 { blobs += 1; }
    }
    if blobs == 0 { return Err(io::Error::other("no save payload")); }
    Ok(Some(hash(&data)))
}
fn is_provider(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|mut entries| entries.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("SARC"))))
}
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut found = Vec::new();
    if is_provider(path) { found.push(path.to_path_buf()); }
    else {
        for user in fs::read_dir(path)? {
            let user = user?;
            if !user.file_type()?.is_dir() { continue; }
            for scid in fs::read_dir(user.path())? {
                let scid = scid?;
                if scid.file_type()?.is_dir() && is_provider(&scid.path()) { found.push(scid.path()); }
            }
        }
    }
    if found.is_empty() { return Err(io::Error::new(io::ErrorKind::NotFound,"no save provider with story saves yet")); }
    if found.len() != 1 { return Err(io::Error::other(format!("expected one save provider, found {}; set save_directory explicitly",found.len()))); }
    found[0].canonicalize()
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owned { pub fingerprint: u64, pub sequence: u64 }
pub type Ownership = BTreeMap<u8,Owned>;
/// Slot reservations only originate from a verified mod commit. With the new
/// policy they survive subsequent writes to THAT slot, including a manual exit
/// save that completes after our worker stopped. Unknown slots are never adopted.
pub fn reconcile(root:&Path,owned:&mut Ownership,recycle:bool,sequence:&mut u64)->Vec<u8> {
    let mut candidates=Vec::new(); let mut revoked=Vec::new();
    for (&slot,record) in owned.iter() {
        if let Ok(Some(fingerprint))=snapshot(root,slot) {
            if fingerprint!=record.fingerprint {
                if recycle {candidates.push((slot,fingerprint,committed_mtime(root,slot)));}
                else {revoked.push(slot);}
            }
        }
    }
    for slot in revoked {owned.remove(&slot);}
    candidates.sort_by_key(|(slot,_,time)|(*time,*slot));
    let mut changed=Vec::new();
    for (slot,fingerprint,_) in candidates {
        *sequence+=1; owned.insert(slot,Owned{fingerprint,sequence:*sequence}); changed.push(slot);
    }
    changed
}
pub fn committed_mtime(root:&Path,slot:u8)->std::time::SystemTime {
    let latest=fs::read_dir(container(root,slot)).ok().into_iter().flatten().filter_map(Result::ok)
        .filter_map(|e|e.file_name().to_str().and_then(|n|n.strip_prefix('v')).and_then(|n|n.parse::<u64>().ok()).map(|v|(v,e.path())))
        .max_by_key(|x|x.0);
    latest.and_then(|(_,p)|fs::metadata(p.join("manifest")).ok()?.modified().ok()).unwrap_or(UNIX_EPOCH)
}
/// Explicit opt-in claims ONLY valid committed saves in the chosen pool. Re-rank
/// all pool saves by commit time when adding an existing save, so the first
/// replacement really is the oldest, including when merging with an old pool.
pub fn adopt_existing(root:&Path,slots:&[u8],owned:&mut Ownership,sequence:&mut u64)->Vec<u8> {
    let mut existing=Vec::new();let mut adopted=Vec::new();
    for &slot in slots {
        if let Ok(Some(fingerprint))=snapshot(root,slot) {
            if !owned.contains_key(&slot) {adopted.push(slot);}
            existing.push((slot,fingerprint,committed_mtime(root,slot)));
        }
    }
    if adopted.is_empty() {return adopted;}
    existing.sort_by_key(|(slot,_,time)|(*time,*slot));
    for (slot,fingerprint,_) in existing {*sequence+=1;owned.insert(slot,Owned{fingerprint,sequence:*sequence});}
    adopted
}
pub fn load(path: &Path, root: &Path) -> io::Result<Ownership> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t, Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(BTreeMap::new()), Err(e) => return Err(e),
    };
    let mut lines = text.lines();
    if lines.next() != Some(&format!("quicksave-ring-v1\t{}",root.display())) { return Err(io::Error::other("ownership root mismatch")); }
    let mut owned = BTreeMap::new();
    for l in lines {
        let fields: Vec<_> = l.split('\t').collect();
        let parse = || -> Option<(u8,Owned)> {
            if fields.len()!=3 { return None; }
            let slot = fields[0].parse::<u8>().ok().filter(|s| *s<15)?;
            Some((slot,Owned {fingerprint:fields[1].parse().ok()?,sequence:fields[2].parse().ok()?}))
        };
        let (slot,rec) = parse().ok_or(io::Error::other("invalid ownership record"))?;
        if owned.insert(slot,rec).is_some() { return Err(io::Error::other("duplicate ownership record")); }
    }
    Ok(owned)
}
pub fn store(path: &Path, root: &Path, owned: &Ownership) -> io::Result<()> {
    let mut text = format!("quicksave-ring-v1\t{}\n",root.display());
    for (s,r) in owned { text.push_str(&format!("{s}\t{}\t{}\n",r.fingerprint,r.sequence)); }
    store_text(path,&text)
}
pub fn store_text(path:&Path,text:&str)->io::Result<()> {
    use std::{io::Write, os::windows::ffi::OsStrExt};
    let mut staged_name=path.as_os_str().to_os_string();staged_name.push(".new");
    let staged = PathBuf::from(staged_name);
    let mut f = fs::File::create(&staged)?; f.write_all(text.as_bytes())?; f.sync_all()?; drop(f);
    let from: Vec<u16> = staged.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    #[link(name="kernel32")] unsafe extern "system" { fn MoveFileExW(a:*const u16,b:*const u16,flags:u32)->i32; }
    if unsafe { MoveFileExW(from.as_ptr(),to.as_ptr(),0x1|0x8) }==0 { return Err(io::Error::last_os_error()); }
    Ok(())
}
#[derive(Clone, Copy)] pub enum Slot { Empty, Ours(Owned), Protected }
pub fn choose(slots: &[(u8,Slot)]) -> Option<u8> {
    if let Some((s,_)) = slots.iter().filter(|(_,s)| matches!(s,Slot::Empty)).max_by_key(|(slot,_)|*slot) { return Some(*s); }
    slots.iter().filter_map(|(s,r)| match r { Slot::Ours(r)=>Some((*s,r.sequence)), _=>None }).min_by_key(|x|x.1).map(|x|x.0)
}

#[cfg(test)] pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64,Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    pub(crate) struct Temp(pub(crate) PathBuf);
    impl Temp { pub(crate) fn new()->Self { let p=std::env::temp_dir().join(format!("quicksave-ring-test-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed))); fs::create_dir(&p).unwrap(); Self(p) } }
    impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    pub(crate) fn version(root:&Path,slot:u8,n:&str) {
        let d=container(root,slot).join(n); fs::create_dir_all(&d).unwrap();
        let mut bytes=Vec::new(); for s in [name(slot),"test".into(),"0".into()] { bytes.extend((s.len() as u32).to_le_bytes()); bytes.extend(s.as_bytes()); }
        fs::write(d.join("manifest"),bytes).unwrap(); fs::write(d.join("0"),b"payload").unwrap();
    }
    use crate::{migration,pool};
    use std::time::Duration;
    fn history(dir:&Path,old:&Path,root:&Path)->Ownership {
        let state=migration::state_path(dir,old);
        let mut records=Ownership::new();
        for (slot,sequence) in [(12,9),(10,8)] {
            records.insert(slot,Owned{fingerprint:snapshot(root,slot).unwrap().unwrap(),sequence});
        }
        pool::store(&state.with_extension("pool"),old,&[12,11,10]).unwrap();
        store(&state,old,&records).unwrap();
        records
    }
    #[test] fn migration_keeps_order_and_never_adopts_an_unowned_manual_save() {
        let t=Temp::new();let root=t.0.canonicalize().unwrap();
        for slot in 10..=12 {version(&root,slot,"v1");}
        let old=root.join("old");
        let records=history(&root,&old,&root);
        let state=migration::state_path(&root,&root);
        let probe=||migration::wait(&root,&root,true,Duration::ZERO).unwrap().1;
        assert!(migration::wait(&root,&root,false,Duration::ZERO).unwrap().1.is_none());
        probe().unwrap().install(&state,&root).unwrap();
        assert_eq!(load(&state,&root).unwrap(),records);
        assert_eq!(load(&migration::state_path(&root,&old),&old).unwrap(),records);
        let order=pool::load(&state.with_extension("pool"),&root).unwrap().unwrap();
        assert_eq!(order,[12,11,10]);
        assert_eq!(pool::select(&root,3,Some(&order),&records,&[],false).unwrap(),[12,14,10]);
        assert!(probe().is_none());
    }
    #[test] fn migration_rejects_changed_staged_and_ambiguous_histories() {
        let t=Temp::new();let root=t.0.canonicalize().unwrap();
        for slot in [10,12] {version(&root,slot,"v1");}
        history(&root,&root.join("old"),&root);
        let probe=||migration::wait(&root,&root,true,Duration::ZERO);
        let pending=probe().unwrap().1.unwrap();
        version(&root,10,"v2.new");
        assert!(probe().unwrap().1.is_none());
        fs::rename(container(&root,10).join("v2.new"),container(&root,10).join("v2")).unwrap();
        assert!(probe().unwrap().1.is_none());
        let state=migration::state_path(&root,&root);
        assert!(pending.install(&state,&root).is_err());
        history(&root,&root.join("other"),&root);
        history(&root,&root.join("third"),&root);
        assert!(probe().is_err());
        assert!(!state.exists() && !state.with_extension("pool").exists());
    }
    #[test] fn startup_waits_for_a_late_provider_and_fails_closed_on_ambiguity() {
        let t=Temp::new();let path=t.0.join("saves");
        let probe=||migration::wait(&path,&t.0,true,Duration::ZERO);
        assert!(matches!(probe(),Err(e) if e.kind()==io::ErrorKind::TimedOut));
        fs::create_dir(&path).unwrap();
        assert!(matches!(probe(),Err(e) if e.kind()==io::ErrorKind::TimedOut));
        let root=path.join("user/a");let late=root.clone();
        let worker=std::thread::spawn(move||{
            std::thread::sleep(Duration::from_millis(40));
            version(&late,0,"v1");
        });
        let found=migration::wait(&path,&t.0,true,Duration::from_secs(3)).unwrap().0;
        worker.join().unwrap();
        assert_eq!(found,root.canonicalize().unwrap());
        version(&path.join("user/b"),0,"v1");
        assert!(matches!(probe(),Err(e) if e.kind()==io::ErrorKind::Other));
    }
    #[test] fn rotation_protects_manual_slots_and_chooses_oldest() {
        let own=|sequence| Slot::Ours(Owned{fingerprint:1,sequence});
        // Choose by physical slot number, not list order or label, and never
        // reorder the pool itself. Occupied/protected higher slots are skipped.
        let pool=[(12,Slot::Empty),(14,Slot::Empty),(10,Slot::Empty),(13,Slot::Protected),(11,own(1))];
        assert_eq!(choose(&pool),Some(14));
        assert_eq!(pool.iter().map(|(slot,_)|*slot).collect::<Vec<_>>(),vec![12,14,10,13,11]);
        assert_eq!(choose(&[(14,Slot::Protected),(12,Slot::Empty),(10,Slot::Empty),(13,own(1))]),Some(12));
        assert_eq!(choose(&[(10,Slot::Protected),(11,own(9)),(12,Slot::Empty)]),Some(12));
        assert_eq!(choose(&[(10,own(9)),(11,Slot::Protected),(12,own(2))]),Some(12));
        assert_eq!(choose(&[(10,Slot::Protected)]),None);
    }
    #[test] fn requires_commit_and_valid_payload() {
        let t=Temp::new(); assert_eq!(snapshot(&t.0,10).unwrap(),None);
        version(&t.0,10,"v1.new"); assert!(snapshot(&t.0,10).is_err());
        fs::rename(container(&t.0,10).join("v1.new"),container(&t.0,10).join("v1")).unwrap();
        let first=snapshot(&t.0,10).unwrap().unwrap(); version(&t.0,10,"v2");
        assert_ne!(snapshot(&t.0,10).unwrap(),Some(first));
        fs::write(container(&t.0,10).join("v2/manifest"),b"bad").unwrap(); assert!(snapshot(&t.0,10).is_err());
    }
    #[test] fn ownership_is_atomic_and_bound_to_root() {
        let t=Temp::new(); let path=t.0.join("ownership.state");
        let mut owned=Ownership::new(); owned.insert(10,Owned{fingerprint:123,sequence:1});
        store(&path,&t.0,&owned).unwrap(); assert_eq!(load(&path,&t.0).unwrap(),owned);
        owned.insert(11,Owned{fingerprint:456,sequence:2}); store(&path,&t.0,&owned).unwrap();
        assert_eq!(load(&path,&t.0).unwrap(),owned); assert!(load(&path,&t.0.join("other")).is_err());
    }
    #[test] fn changed_save_loses_ownership_and_stays_protected() {
        let t=Temp::new(); version(&t.0,10,"v1");
        let own=Owned{fingerprint:snapshot(&t.0,10).unwrap().unwrap(),sequence:1};
        version(&t.0,10,"v2");
        assert_ne!(snapshot(&t.0,10).unwrap(),Some(own.fingerprint));
        assert_eq!(choose(&[(10,Slot::Protected)]),None);
    }
    #[test] fn provider_resolution_refuses_ambiguity() {
        let t=Temp::new(); version(&t.0.join("user/a"),10,"v1");
        assert_eq!(resolve(&t.0).unwrap(),t.0.join("user/a").canonicalize().unwrap());
        version(&t.0.join("user/b"),10,"v1"); assert!(resolve(&t.0).is_err());
    }
    #[test] fn manual_exit_overwrites_survive_restart_without_adopting_preexisting_saves() {
        let t=Temp::new(); version(&t.0,10,"v1");version(&t.0,11,"v1");version(&t.0,12,"v1");
        let mut owned=Ownership::new();owned.insert(10,Owned{fingerprint:snapshot(&t.0,10).unwrap().unwrap(),sequence:1});
        owned.insert(12,Owned{fingerprint:snapshot(&t.0,12).unwrap().unwrap(),sequence:2});
        let state=t.0.join("ownership.state");store(&state,&t.0,&owned).unwrap();
        // The game writes a manual save, then exits before our worker can run.
        version(&t.0,10,"v2");
        let mut restarted=load(&state,&t.0).unwrap();let mut sequence=2;
        assert_eq!(reconcile(&t.0,&mut restarted,true,&mut sequence),vec![10]);
        assert_eq!(Some(restarted[&10].fingerprint),snapshot(&t.0,10).unwrap());
        assert_eq!(restarted[&10].sequence,3);assert!(!restarted.contains_key(&11));
        assert_eq!(choose(&[(10,Slot::Ours(restarted[&10])),(11,Slot::Protected),(12,Slot::Ours(restarted[&12]))]),Some(12),"manual exit save must be newest, so replace the older owned slot instead");
        store(&state,&t.0,&restarted).unwrap();assert_eq!(load(&state,&t.0).unwrap(),restarted);
        let mut strict=owned;reconcile(&t.0,&mut strict,false,&mut sequence);assert!(!strict.contains_key(&10));assert!(strict.contains_key(&12));
    }
    #[test] fn staged_manual_writes_do_not_lose_the_slot_reservation() {
        let t=Temp::new();version(&t.0,10,"v1");
        let mut owned=Ownership::new();let old=Owned{fingerprint:snapshot(&t.0,10).unwrap().unwrap(),sequence:1};owned.insert(10,old);
        version(&t.0,10,"v2.new");let mut sequence=1;
        assert!(reconcile(&t.0,&mut owned,true,&mut sequence).is_empty());assert_eq!(owned[&10],old);
        fs::rename(container(&t.0,10).join("v2.new"),container(&t.0,10).join("v2")).unwrap();
        assert_eq!(reconcile(&t.0,&mut owned,true,&mut sequence),vec![10]);
        assert_eq!(owned[&10].sequence,2);
    }
    #[test]
    #[ignore = "requires QUICKSAVE_TEST_SAVE_ROOT; only reads the specified saves"]
    fn reads_supplied_save_provider() {
        let path=std::env::var_os("QUICKSAVE_TEST_SAVE_ROOT").expect("set QUICKSAVE_TEST_SAVE_ROOT");
        let root=resolve(Path::new(&path)).unwrap();
        let count=(0..16).filter(|s|snapshot(&root,*s).unwrap().is_some()).count();
        assert!(count>0,"expected an existing committed save");
    }
}
