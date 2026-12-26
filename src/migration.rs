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
        let Some(history) = candidate(&file.path()) else { continue };
        match history.matches(root) {
            Ok(false) => continue,
            Err(e) => { incomplete = Some(e); continue; }
            Ok(true) if matched.is_some() => return Err(io::Error::other("multiple matching rotations; keep just one matching .state/.pool pair in mods")),
            Ok(true) => matched = Some(history),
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
