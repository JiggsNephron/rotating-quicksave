//! Discover a copied automatic rotation without opening any path from a sidecar.
use crate::{log_msg, pool, storage::{self, Ownership}};
use std::{fs, io, path::{Path, PathBuf}, time::{Duration, Instant}};

pub fn state_path(dir: &Path, root: &Path) -> PathBuf {
    let id = storage::hash(root.to_string_lossy().as_bytes());
    dir.join(format!("quicksave-ring-{id:016x}.state"))
}

pub struct History {
    slots: Vec<u8>,
    records: Ownership,
}

impl History {
    fn matches(&self, root: &Path) -> io::Result<bool> {
        let mut pending = false;
        for (&slot, record) in &self.records {
            match storage::snapshot(root, slot) {
                Ok(Some(f)) if f != record.fingerprint => return Ok(false),
                Ok(Some(_)) => (),
                Ok(None) | Err(_) => pending = true,
            }
        }
        if pending {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, "copied save history incomplete or unreadable"));
        }
        Ok(true)
    }

    pub fn install(self, state: &Path, root: &Path) -> io::Result<()> {
        let pool_path = state.with_extension("pool");
        if state.try_exists()? || pool_path.try_exists()? || !self.matches(root)? {
            return Err(io::Error::other("save history changed during migration"));
        }
        // Write the order first. An interrupted migration cannot grant ownership.
        pool::store(&pool_path, root, &self.slots)?;
        if let Err(e) = storage::store(state, root, &self.records) {
            let _ = fs::remove_file(&pool_path);
            return Err(e);
        }
        log_msg!("Migrated {} verified rotating saves to this provider, preserving labels and rotation order", self.records.len());
        Ok(())
    }
}

fn candidate(path: &Path) -> Option<History> {
    let text = fs::read_to_string(path).ok()?;
    let old = Path::new(text.lines().next()?.strip_prefix("quicksave-ring-v1\t")?);
    if !old.is_absolute() || state_path(path.parent()?, old) != path { return None; }
    let slots = pool::load(&path.with_extension("pool"), old).ok()??;
    let records = storage::load(path, old).ok()?;
    if records.is_empty() || records.iter().any(|(slot,r)| {
        !slots.contains(slot) || r.sequence == 0 || r.sequence > i64::MAX as u64
    }) { return None; }
    Some(History { slots, records })
}

// Some importers reset modification times. Only consult the known VODKA
// provider, never a path read from a state file.
fn verified_copy(path: &Path, root: &Path, history: &mut History) -> Option<()> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    let source = storage::resolve(&roaming.join("app.skuza.vodka/data/7952987A/saves")).ok()?;
    if source == root || state_path(path.parent()?, &source) != path { return None; }
    verify_records(&source, root, history).ok()?
}

fn verify_records(source: &Path, root: &Path, history: &mut History) -> io::Result<Option<()>> {
    if !history.matches(source)? { return Ok(None); }
    let mut records = history.records.clone();
    for (&slot, record) in &mut records {
        let Some(before) = storage::snapshot(root, slot)? else { return Ok(None) };
        if !same_tree(&storage::container(source,slot), &storage::container(root,slot), 1)?
            || storage::snapshot(root,slot)? != Some(before) { return Ok(None); }
        record.fingerprint = before;
    }
    if !history.matches(source)? { return Ok(None); }
    history.records = records;
    Ok(Some(()))
}

fn same_tree(a: &Path, b: &Path, depth: u8) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    let x = fs::symlink_metadata(a)?;
    let y = fs::symlink_metadata(b)?;
    if (x.file_attributes() | y.file_attributes()) & 0x400 != 0 { return Ok(false); }
    if x.is_file() && y.is_file() {
        return Ok(x.len() == y.len() && x.len() <= 32*1024*1024 && fs::read(a)? == fs::read(b)?);
    }
    if !x.is_dir() || !y.is_dir() || depth > 2 { return Ok(false); }
    let names = |p: &Path| -> io::Result<std::collections::BTreeSet<_>> {
        fs::read_dir(p)?.map(|e| e.map(|e| e.file_name())).collect()
    };
    let entries = names(a)?;
    if entries != names(b)? { return Ok(false); }
    for name in entries {
        if !same_tree(&a.join(&name), &b.join(&name), depth+1)? { return Ok(false); }
    }
    Ok(true)
}

#[test]
fn timestamp_change_requires_identical_contents() {
    use crate::storage::tests::{Temp, version};
    let src = Temp::new();
    let dst = Temp::new();
    version(&src.0, 10, "v1");
    version(&dst.0, 10, "v1");
    let original = storage::snapshot(&src.0, 10).unwrap().unwrap();
    let mut h = History {
        slots: vec![10],
        records: Ownership::from([(10, storage::Owned { fingerprint: original, sequence: 42 })]),
    };
    let blob = storage::container(&dst.0, 10).join("v1/0");
    fs::write(&blob, b"changed").unwrap();
    assert!(verify_records(&src.0, &dst.0, &mut h).unwrap().is_none());
    assert_eq!(h.records[&10].fingerprint, original);
    fs::write(&blob, b"payload").unwrap();
    fs::File::options().write(true).open(&blob).unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1234567890)).unwrap();
    assert!(!h.matches(&dst.0).unwrap());
    verify_records(&src.0, &dst.0, &mut h).unwrap().unwrap();
    assert!(h.matches(&dst.0).unwrap());
    assert_eq!(h.records[&10].sequence, 42);
}

fn discover(dir: &Path, root: &Path) -> io::Result<Option<History>> {
    let state = state_path(dir, root);
    if state.try_exists()? || state.with_extension("pool").try_exists()? { return Ok(None); }
    let mut matched = None;
    let mut incomplete = None;
    for file in fs::read_dir(dir)? {
        let file = file?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("quicksave-ring-") || !name.ends_with(".state") || !file.file_type()?.is_file() { continue; }
        let Some(mut history) = candidate(&file.path()) else { continue };
        match history.matches(root) {
            Ok(false) if verified_copy(&file.path(), root, &mut history).is_none() => continue,
            Err(e) => { incomplete = Some(e); continue; }
            Ok(_) if matched.is_some() => return Err(io::Error::other("multiple matching rotations; keep just one matching .state/.pool pair in mods")),
            Ok(_) => matched = Some(history),
        }
    }
    if matched.is_none() && let Some(e) = incomplete { return Err(e); }
    Ok(matched)
}

pub fn wait(path: &Path, dir: &Path, automatic: bool, timeout: Duration) -> io::Result<(PathBuf, Option<History>)> {
    let start = Instant::now();
    let mut announced = false;
    loop {
        let result = storage::resolve(path).and_then(|root| {
            let history = if automatic { discover(dir, &root)? } else { None };
            Ok((root, history))
        });
        match result {
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::WouldBlock) => {
                let left = timeout.saturating_sub(start.elapsed());
                if left.is_zero() {
                    if e.kind() == io::ErrorKind::WouldBlock {
                        log_msg!("No complete history match after waiting. Existing saves remain subject to normal protection.");
                        return storage::resolve(path).map(|r| (r,None));
                    }
                    return Err(io::Error::new(io::ErrorKind::TimedOut,format!("waited {}s: {e}",timeout.as_secs())));
                }
                if !announced {
                    log_msg!("Waiting up to {}s for save directory and copied saves: {e}", timeout.as_secs());
                    announced = true;
                }
                std::thread::sleep(left.min(Duration::from_millis(500)));
            }
            other => return other,
        }
    }
}
