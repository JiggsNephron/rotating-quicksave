//! Stable automatic pool selection. This module never writes game saves.
use crate::storage::{self,Ownership};
use std::{fs,io,path::Path};

fn eligible(root:&Path,slot:u8,owned:&Ownership,allow_existing:bool)->bool {
    if owned.contains_key(&slot) {return true;}
    match storage::snapshot(root,slot) {Ok(None)=>true,Ok(Some(_))=>allow_existing,Err(_)=>false}
}
pub fn select(root:&Path,count:usize,remembered:Option<&[u8]>,owned:&Ownership,preferred:&[u8],allow_existing:bool)->io::Result<Vec<u8>> {
    if count==0 || count>15 {return Err(io::Error::other("slot_count must be 1..15"));}
    let mut positions=vec![None;count];
    if let Some(old)=remembered {
        for (i,&slot) in old.iter().take(count).enumerate() {
            if slot<15 && eligible(root,slot,owned,allow_existing) {positions[i]=Some(slot);}
        }
    } else {
        // Migrate old ownership in its old configured order before adding empty slots.
        let mut previous=Vec::new();
        for slot in preferred.iter().chain(owned.keys()) {
            if owned.contains_key(slot) && !previous.contains(slot) {previous.push(*slot);}
        }
        for (i,slot) in previous.into_iter().take(count).enumerate() {positions[i]=Some(slot);}
    }
    let used=|positions:&[Option<u8>],s:u8|positions.contains(&Some(s));
    let vacancies=positions.iter().filter(|s|s.is_none()).count();
    // Prefer the highest empty physical slots. Sort the chosen set for stable labels.
    let mut empty:Vec<u8>=(0..15).rev().filter(|s|!used(&positions,*s) && matches!(storage::snapshot(root,*s),Ok(None))).take(vacancies).collect();
    empty.sort_unstable();
    for slot in empty {if let Some(p)=positions.iter_mut().find(|p|p.is_none()){*p=Some(slot);}}
    if allow_existing {
        let vacancies=positions.iter().filter(|s|s.is_none()).count();
        let mut candidates:Vec<_>=(0..15).filter(|s|!used(&positions,*s))
            .filter_map(|s|storage::snapshot(root,s).ok().flatten().map(|_|(s,storage::committed_mtime(root,s)))).collect();
        candidates.sort_by_key(|(slot,time)|(*time,*slot));
        let mut selected:Vec<_>=candidates.into_iter().take(vacancies).map(|x|x.0).collect();selected.sort_unstable();
        for slot in selected {if let Some(p)=positions.iter_mut().find(|p|p.is_none()){*p=Some(slot);}}
    }
    let available=positions.iter().filter(|s|s.is_some()).count();
    if available!=count {return Err(io::Error::other(format!("requested {count} rotating slots, but only {available} are available; reduce slot_count or set protect_existing_saves=off to allow oldest existing saves")));}
    Ok(positions.into_iter().flatten().collect())
}
pub fn load(path:&Path,root:&Path)->io::Result<Option<Vec<u8>>> {
    let text=match fs::read_to_string(path) {Ok(s)=>s,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None),Err(e)=>return Err(e)};
    let mut lines=text.lines();
    if lines.next()!=Some(&format!("quicksave-ring-pool-v1\t{}",root.display())) {return Err(io::Error::other("pool root mismatch"));}
    let mut slots=Vec::new();
    for l in lines {
        let slot=l.parse::<u8>().ok().filter(|s|*s<15).ok_or(io::Error::other("invalid pool slot"))?;
        if slots.contains(&slot) {return Err(io::Error::other("duplicate pool slot"));}slots.push(slot);
    }
    Ok(Some(slots))
}
pub fn store(path:&Path,root:&Path,slots:&[u8])->io::Result<()> {
    let mut text=format!("quicksave-ring-pool-v1\t{}\n",root.display());
    for slot in slots {text.push_str(&format!("{slot}\n"));}
    storage::store_text(path,&text)
}

#[cfg(test)] mod tests {
    use super::*;
    use std::{path::PathBuf,sync::atomic::{AtomicU64,Ordering},time::{Duration,UNIX_EPOCH}};
    static NEXT:AtomicU64=AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {fn new()->Self{let p=std::env::temp_dir().join(format!("quicksave-pool-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&p).unwrap();Self(p)}}
    impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    fn save(root:&Path,slot:u8,age:u64) {
        let path=storage::container(root,slot).join("v1");fs::create_dir_all(&path).unwrap();
        let mut m=Vec::new();for text in [storage::name(slot),"test".into(),"0".into()] {m.extend((text.len() as u32).to_le_bytes());m.extend(text.as_bytes());}
        fs::write(path.join("manifest"),m).unwrap();fs::write(path.join("0"),b"payload").unwrap();
        let f=fs::File::options().write(true).open(path.join("manifest")).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH+Duration::from_secs(age))).unwrap();
    }
    #[test] fn fresh_pool_uses_11_to_15_and_persists_when_other_saves_change() {
        let t=Temp::new();let owned=Ownership::new();
        let first=select(&t.0,5,None,&owned,&[],false).unwrap();assert_eq!(first,vec![10,11,12,13,14]);
        let path=t.0.join("pool");store(&path,&t.0,&first).unwrap();assert_eq!(load(&path,&t.0).unwrap(),Some(first.clone()));
        save(&t.0,0,1);assert_eq!(select(&t.0,5,Some(&first),&owned,&[],false).unwrap(),first);
        let bigger=select(&t.0,7,Some(&first),&owned,&[],false).unwrap();assert_eq!(&bigger[..5],&first);assert_eq!(&bigger[5..],&[8,9]);
        assert_eq!(select(&t.0,3,Some(&bigger),&owned,&[],false).unwrap(),vec![10,11,12]);
    }
    #[test] fn full_game_adopts_exact_oldest_slots_only_when_allowed() {
        let t=Temp::new();for slot in 0..15 {save(&t.0,slot,1000+u64::from(slot));}
        for (i,slot) in [4,7,8,9,10].into_iter().enumerate(){save(&t.0,slot,10+i as u64);}
        assert!(select(&t.0,5,None,&Ownership::new(),&[],false).is_err());
        assert_eq!(select(&t.0,5,None,&Ownership::new(),&[],true).unwrap(),vec![4,7,8,9,10]);
    }
    #[test] fn empty_slots_precede_old_saves_and_existing_owned_pool_is_reused() {
        let t=Temp::new();for slot in 0..13 {save(&t.0,slot,100+u64::from(slot));}
        let selected=select(&t.0,5,None,&Ownership::new(),&[],true).unwrap();
        assert!(selected.contains(&13)&&selected.contains(&14));assert_eq!(&selected[2..],&[0,1,2]);
        let mut owned=Ownership::new();owned.insert(10,storage::Owned{fingerprint:1,sequence:1});
        let migrated=select(&t.0,3,None,&owned,&[10],true).unwrap();assert_eq!(migrated,vec![10,13,14]);
    }
    #[test] fn explicit_takeover_stays_inside_pool_and_preserves_oldest_order() {
        let t=Temp::new();for slot in 0..15 {save(&t.0,slot,100+u64::from(slot));}
        let mut owned=Ownership::new();let mut sequence=0;
        let adopted=storage::adopt_existing(&t.0,&[4,7,8,9,10],&mut owned,&mut sequence);
        assert_eq!(adopted,vec![4,7,8,9,10]);assert_eq!(owned.len(),5);
        let slots:Vec<_>=[4,7,8,9,10].into_iter().map(|s|(s,storage::Slot::Ours(owned[&s]))).collect();
        assert_eq!(storage::choose(&slots),Some(4));
        assert!(!owned.contains_key(&0));assert!(!owned.contains_key(&14));
        assert!(storage::adopt_existing(&t.0,&[4,7,8,9,10],&mut owned,&mut sequence).is_empty());
        assert_eq!(sequence,5,"unchanged pool must not be re-ranked on each poll");
    }
}
