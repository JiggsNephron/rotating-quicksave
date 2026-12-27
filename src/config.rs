use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Debug)]
pub struct Config {
    pub key: i32,
    pub slots: Vec<u8>,
    pub autosave: bool,
    pub interval: u64,
    pub beep: bool,
    pub directory: String,
    pub recycle_manual: bool,
    pub name_saves: bool,
    pub save_names: Option<Vec<String>>,
    pub protect_existing: bool,
    pub slot_count: usize,
    pub automatic_slots: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self { key: 0x75, slots: (10..15).collect(), autosave: false,
            interval: 300, beep: true, directory: "auto".into(), recycle_manual: true,
            name_saves: true, save_names: None, protect_existing: true,
            slot_count: 5, automatic_slots: true }
    }
}
fn boolean(s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => Ok(true),
        "off" | "false" | "0" => Ok(false),
        _ => Err(format!("expected on/off, got {s}")),
    }
}
pub fn parse(s: &str) -> Result<Config, String> {
    let mut c = Config::default();
    let mut explicit_slots=false; let mut explicit_count=false;
    for (i, line) in s.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') { continue; }
        let (key, value) = line.split_once('=').ok_or(format!("line {}: expected key=value", i+1))?;
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "key" => {
                let upper = value.to_ascii_uppercase();
                let n = upper.strip_prefix('F').and_then(|n| n.parse::<i32>().ok())
                    .filter(|n| (1..=24).contains(n)).ok_or("key must be F1..F24")?;
                c.key = 0x6f + n;
            },
            "slots" => {
                explicit_slots=true;
                let mut slots = Vec::new();
                for part in value.split(',') {
                    let part = part.trim();
                    let (a,b) = if let Some((a,b)) = part.split_once('-') {
                        (a.trim().parse::<u8>().map_err(|_| "invalid slot")?,
                         b.trim().parse::<u8>().map_err(|_| "invalid slot")?)
                    } else { let n = part.parse::<u8>().map_err(|_| "invalid slot")?; (n,n) };
                    if a == 0 || b > 15 || a > b { return Err("slots must be in 1..15, ascending ranges".into()); }
                    for n in a..=b { if !slots.contains(&(n-1)) { slots.push(n-1); } }
                }
                if slots.is_empty() { return Err("select at least one slot".into()); }
                c.slots = slots;
            },
            "autosave" => c.autosave = boolean(value)?,
            "interval_seconds" => {
                c.interval = value.parse().map_err(|_| "invalid interval_seconds")?;
                if !(60..=86400).contains(&c.interval) { return Err("interval_seconds must be 60..86400".into()); }
            },
            "beep_on_success" => c.beep = boolean(value)?,
            "save_directory" => c.directory = value.trim_matches('"').into(),
            "recycle_manual_overwrites" => c.recycle_manual = boolean(value)?,
            "protect_existing_saves" => c.protect_existing = boolean(value)?,
            "slot_count" => {
                c.slot_count=value.parse::<usize>().map_err(|_|"slot_count must be 1..15")?;
                if !(1..=15).contains(&c.slot_count) {return Err("slot_count must be 1..15".into());}
                explicit_count=true;
            },
            "name_saves" => c.name_saves = boolean(value)?,
            "save_names" => {
                c.save_names = if value.is_empty() {None} else {
                    let names:Vec<String> = value.split(',').map(|s|s.trim().to_owned()).collect();
                    if names.iter().any(|s|s.is_empty() || s.len()>48 || s.contains('\0')) {return Err("save_names entries must be 1..48 UTF-8 bytes, without NUL".into());}
                    Some(names)
                };
            },
            _ => return Err(format!("unknown setting: {}", key.trim())),
        }
    }
    c.automatic_slots=explicit_count || !explicit_slots;
    let count=if c.automatic_slots {c.slot_count}else{c.slots.len()};
    if c.save_names.as_ref().is_some_and(|n|n.len()!=count) {return Err("save_names must have one name per configured slot (or leave it blank for automatic numbering)".into());}
    Ok(c)
}
pub fn load(dir: &Path) -> Result<Config, String> {
    parse(&fs::read_to_string(dir.join("quicksave_ring.ini")).map_err(|e| format!("read config: {e}"))?)
}
pub fn expand(s: &str) -> PathBuf {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '%' { out.push(c); continue; }
        let name: String = chars.by_ref().take_while(|&c| c != '%').collect();
        out.push_str(&std::env::var(&name).unwrap_or(format!("%{name}%")));
    }
    out.into()
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn custom_slots_and_key() {
        let c = parse("key=F8\nslots=6-10,15,7\nautosave=on\ninterval_seconds=180").unwrap();
        assert_eq!(c.slots, vec![5,6,7,8,9,14]); assert_eq!(c.key, 0x77);
        assert!(c.autosave); assert_eq!(c.interval,180);
    }
    #[test] fn refuses_invalid_config_instead_of_falling_back() {
        for s in ["slots=0-5", "slots=11-16", "slots=15-11", "slots=", "key=F25", "autosave=maybe", "interval_seconds=0", "slost=1-5"] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
    #[test] fn manual_recycling_and_numbering_default_on_for_existing_ini() {
        let c=parse("key=F6\nslots=11-15\nautosave=on").unwrap();
        assert!(c.recycle_manual && c.name_saves && c.save_names.is_none());
        let c=parse("slots=11-12\nsave_names=Exit,Before mission\nrecycle_manual_overwrites=off\nname_saves=off").unwrap();
        assert!(!c.recycle_manual && !c.name_saves);
        assert_eq!(c.save_names.unwrap(),vec!["Exit","Before mission"]);
        assert!(parse("slots=11-15\nsave_names=One,Two").is_err());
        assert!(parse("slots=11-12\nsave_names=One,").is_err());
    }
    #[test] fn count_mode_is_default_and_overrides_legacy_range_only_when_requested() {
        let c=parse("").unwrap();assert!(c.automatic_slots && c.protect_existing);assert_eq!(c.slot_count,5);
        let c=parse("slots=6-15").unwrap();assert!(!c.automatic_slots);assert_eq!(c.slots.len(),10);
        let c=parse("slots=11-15\nslot_count=10\nprotect_existing_saves=off").unwrap();
        assert!(c.automatic_slots && !c.protect_existing);assert_eq!(c.slot_count,10);
        assert!(parse("slot_count=0").is_err());assert!(parse("slot_count=16").is_err());
        assert!(parse("slot_count=5\nprotect_existing_saves=maybe").is_err());
    }
}

/// Select the active runtime's save root without searching another runtime's data.
pub fn save_directory(setting: &str, host: &Path) -> Result<PathBuf, String> {
    if !setting.eq_ignore_ascii_case("auto") { return Ok(expand(setting)); }
    automatic_save_directory(host, |name| std::env::var_os(name))
}
fn automatic_save_directory(host: &Path, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Result<PathBuf, String> {
    let variable = |name: &str| env(name).and_then(|value| {
        let value = value.to_str().map(|s| s.trim().trim_matches('"').trim().into())
            .unwrap_or(value);
        if value.is_empty() { None } else { Some(PathBuf::from(value)) }
    });
    let required = |name: &str| variable(name).ok_or_else(||
        format!("{name} is unavailable; set save_directory explicitly"));
    let exe = host.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if exe.eq_ignore_ascii_case("vodka.exe") {
        Ok(required("APPDATA")?.join("app.skuza.vodka/data/7952987A/saves"))
    } else if exe.eq_ignore_ascii_case("tequila.exe") {
        // Native inherits Tequila's chosen data directory. Classic can also
        // use an existing portable folder beside the executable.
        let data = if let Some(data) = variable("LARP_DATA_DIR") {
            data
        } else {
            let dir = host.parent().filter(|p| p.is_absolute())
                .ok_or("Tequila install path unavailable; set save_directory explicitly")?;
            if dir.file_name().and_then(|n| n.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("native")) {
                return Err("Tequila Native did not provide LARP_DATA_DIR; set save_directory explicitly".into());
            }
            let portable = dir.join("data");
            if portable.is_dir() { portable } else { required("LOCALAPPDATA")?.join("larp/data") }
        };
        Ok(data.join("7952987A/saves"))
    } else if exe.eq_ignore_ascii_case("larp.exe") {
        let data = match variable("LARP_DATA_DIR") {
            Some(data) => data,
            None => required("LOCALAPPDATA")?.join("larp/data"),
        };
        Ok(data.join("7952987A/saves"))
    } else {
        Err(format!("unrecognized runtime '{}'; set save_directory explicitly", host.display()))
    }
}

#[cfg(test)] mod runtime_tests {
    use super::*;
    fn discover(host: &str, vars: &[(&str, &str)]) -> Result<PathBuf, String> {
        automatic_save_directory(Path::new(host), |name|
            vars.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).into()))
    }
    #[test] fn active_runtime_isolates_save_roots() {
        let vars = [("APPDATA", "C:/Roaming"), ("LOCALAPPDATA", "C:/Local"), ("LARP_DATA_DIR", "D:/Larp/data")];
        assert_eq!(discover("C:/Apps/VODKA.EXE", &vars).unwrap(), PathBuf::from("C:/Roaming/app.skuza.vodka/data/7952987A/saves"));
        assert_eq!(discover("D:/Larp/larp.exe", &vars).unwrap(), PathBuf::from("D:/Larp/data/7952987A/saves"));
    }
    #[test] fn larp_default_empty_and_quoted_overrides_match_runtime() {
        assert_eq!(discover("larp.exe", &[("LOCALAPPDATA", "C:/Local")]).unwrap(), PathBuf::from("C:/Local/larp/data/7952987A/saves"));
        let vars = [("LOCALAPPDATA", "C:/Local"), ("LARP_DATA_DIR", " \"\" ")];
        assert_eq!(discover("larp.exe", &vars).unwrap(), PathBuf::from("C:/Local/larp/data/7952987A/saves"));
        assert_eq!(discover("larp.exe", &[("LARP_DATA_DIR", " \"D:/My saves\" ")]).unwrap(), PathBuf::from("D:/My saves/7952987A/saves"));
    }
    #[test] fn tequila_uses_launcher_data_for_both_executables() {
        let vars = [("APPDATA","C:/Roaming"),("LOCALAPPDATA","C:/Local"),("LARP_DATA_DIR"," \"D:/Tequila data\" ")];
        for host in ["F:/Tequila/TEQUILA.EXE","F:/Tequila/native/tequila.exe"] {
            assert_eq!(discover(host,&vars).unwrap(),PathBuf::from("D:/Tequila data/7952987A/saves"));
        }
        assert!(discover("F:/Tequila/native/tequila.exe",&vars[..2]).is_err());
        assert_eq!(save_directory("D:/Manual/saves",Path::new("tequila.exe")).unwrap(),PathBuf::from("D:/Manual/saves"));
    }
    #[test] fn tequila_classic_portable_and_local_defaults() {
        let dir=std::env::temp_dir().join(format!("quick-tequila-{}",std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let host=dir.join("tequila.exe");
        let vars=[("LOCALAPPDATA","C:/Local"),("LARP_DATA_DIR"," ")];
        assert_eq!(discover(host.to_str().unwrap(),&vars).unwrap(),PathBuf::from("C:/Local/larp/data/7952987A/saves"));
        std::fs::create_dir(dir.join("data")).unwrap();
        assert_eq!(discover(host.to_str().unwrap(),&vars).unwrap(),dir.join("data/7952987A/saves"));
        std::fs::remove_dir(dir.join("data")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test] fn missing_configuration_never_falls_back_to_other_runtime() {
        assert!(discover("larp.exe", &[("APPDATA", "C:/Roaming")]).is_err());
        assert!(discover("vodka.exe", &[("LARP_DATA_DIR", "D:/Larp/data")]).is_err());
        assert!(discover("renamed.exe", &[("APPDATA", "C:/Roaming")]).is_err());
        assert_eq!(save_directory("D:/Custom/saves", Path::new("renamed.exe")).unwrap(), PathBuf::from("D:/Custom/saves"));
    }
}
