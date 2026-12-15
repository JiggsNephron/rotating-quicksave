// unb1nd-fixes by unb1nd (GPL-3.0-or-later). See NOTICE.md.

use crate::win32::{
    GetCurrentProcess, K32EnumProcessModules, MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD,
    PAGE_NOACCESS, ReadProcessMemory, VirtualQuery,
};
use std::mem::{size_of, size_of_val, zeroed};

#[derive(Clone, Copy, Debug)]
pub struct GameImage {
    pub base: u64,
    pub size_of_image: u32,
}

pub fn ptr_ok(addr: u64) -> bool {
    (0x1_0000..0x7fff_ffff_0000).contains(&addr)
}

pub fn read_bytes(addr: u64, len: usize) -> Option<Vec<u8>> {
    if !ptr_ok(addr) || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len];
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const _,
            buf.as_mut_ptr().cast(),
            len,
            &mut got,
        )
    };
    (ok != 0 && got == len).then_some(buf)
}

pub fn read<T: Copy>(addr: u64) -> Option<T> {
    if !ptr_ok(addr) {
        return None;
    }
    let mut val = std::mem::MaybeUninit::<T>::uninit();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const _,
            val.as_mut_ptr().cast(),
            size_of::<T>(),
            &mut got,
        )
    };
    if ok != 0 && got == size_of::<T>() {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}

pub fn text_range(base: u64) -> Option<(u64, u64)> {
    let pe = u64::from(read::<u32>(base + 0x3c)?);
    let nsec = read::<u16>(base + pe + 6)?;
    let optsz = u64::from(read::<u16>(base + pe + 20)?);
    for i in 0..u64::from(nsec) {
        let sec = base + pe + 24 + optsz + i * 40;
        if &read::<[u8; 8]>(sec)?[..5] == b".text" {
            let vsize = read::<u32>(sec + 8)?;
            let rva = read::<u32>(sec + 12)?;
            return Some((base + u64::from(rva), base + u64::from(rva) + u64::from(vsize)));
        }
    }
    None
}

type CodeView = ([u8; 16], u32);

fn pe_identity(base: u64) -> Option<(u32, Option<CodeView>)> {
    if read::<u16>(base)? != 0x5a4d {
        return None;
    }
    let pe = base + u64::from(read::<u32>(base + 0x3c)?);
    if read::<u32>(pe)? != 0x0000_4550 || read::<u16>(pe + 0x18)? != 0x20b {
        return None;
    }
    let opt = pe + 0x18;
    let size_of_image: u32 = read(opt + 56)?;
    let dbg_rva: u32 = read(opt + 112 + 6 * 8)?;
    let dbg_size: u32 = read(opt + 112 + 6 * 8 + 4)?;
    for k in 0..(dbg_size / 28).min(16) {
        let entry = base + u64::from(dbg_rva) + u64::from(k) * 28;
        if read::<u32>(entry + 12)? != 2 {
            continue;
        }
        let cv = base + u64::from(read::<u32>(entry + 20)?);
        if read::<u32>(cv)? != 0x5344_5352 {
            continue;
        }
        let guid: [u8; 16] = read(cv + 4)?;
        let age: u32 = read(cv + 20)?;
        return Some((size_of_image, Some((guid, age))));
    }
    Some((size_of_image, None))
}

fn matches_supported_build(base: u64) -> Option<GameImage> {
    let (size, cv) = pe_identity(base)?;
    if size != crate::gd::SIZE_OF_IMAGE {
        return None;
    }
    if let Some((guid, age)) = cv
        && guid == crate::gd::CODEVIEW_GUID
        && age == crate::gd::CODEVIEW_AGE
    {
        return Some(GameImage {
            base,
            size_of_image: size,
        });
    }
    None
}

fn enum_modules() -> Vec<u64> {
    let mut mods = [std::ptr::null_mut(); 2048];
    let mut needed = 0u32;
    let ok = unsafe {
        K32EnumProcessModules(
            GetCurrentProcess(),
            mods.as_mut_ptr(),
            size_of_val(&mods) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let count = (needed as usize / size_of::<usize>()).min(mods.len());
    mods[..count].iter().map(|&m| m as u64).collect()
}

fn scan_64k_regions() -> Vec<u64> {
    let mut out = Vec::new();
    let mut cursor = 0x1_0000u64;
    while cursor < 0x7fff_ffff_0000 {
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
        let res = unsafe {
            VirtualQuery(
                cursor as *const _,
                &mut mbi,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if res == 0 {
            break;
        }
        let base = mbi.BaseAddress as u64;
        if mbi.State == MEM_COMMIT
            && (mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD)) == 0
            && base % 0x1_0000 == 0
        {
            out.push(base);
        }
        cursor = base.saturating_add((mbi.RegionSize as u64).max(0x1000));
    }
    out
}

pub fn find_game() -> Option<GameImage> {
    for base in enum_modules().into_iter().chain(scan_64k_regions()) {
        if let Some(img) = matches_supported_build(base) {
            return Some(img);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::{FreeLibrary, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
    use std::os::windows::ffi::OsStrExt;

    #[test]
    #[ignore = "requires UNB1ND_TEST_IMAGE; maps the PE read-only without executing it"]
    fn identifies_build_image_when_env_set() {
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
        let img = matches_supported_build(base).expect("build 1.0.2.1 should match");
        assert_eq!(img.size_of_image, crate::gd::SIZE_OF_IMAGE);
        let (t0, t1) = text_range(base).expect(".text section should exist");
        assert!(t1 > t0);
        let submix_code = read_bytes(
            base + crate::gd::AUDIO_SUBMIX_SET_OUTPUT_VOLUMES,
            crate::gd::AUDIO_SUBMIX_SET_OUTPUT_VOLUMES_CODE.len(),
        )
        .expect("audio submix prologue readable");
        assert_eq!(
            submix_code.as_slice(),
            crate::gd::AUDIO_SUBMIX_SET_OUTPUT_VOLUMES_CODE
        );
        let varset_code = read_bytes(
            base + crate::gd::AUDIO_SET_VAR,
            crate::gd::AUDIO_SET_VAR_CODE.len(),
        )
        .expect("audio var setter prologue readable");
        assert_eq!(varset_code.as_slice(), crate::gd::AUDIO_SET_VAR_CODE);
        let song_code = read_bytes(
            base + crate::gd::AUDIO_FIND_SONG_TEXT,
            crate::gd::AUDIO_FIND_SONG_TEXT_CODE.len(),
        )
        .expect("radio wheel song text prologue readable");
        assert_eq!(song_code.as_slice(), crate::gd::AUDIO_FIND_SONG_TEXT_CODE);
        let artist_code = read_bytes(
            base + crate::gd::AUDIO_FIND_ARTIST_TEXT,
            crate::gd::AUDIO_FIND_SONG_TEXT_CODE.len(),
        )
        .expect("radio wheel artist text prologue readable");
        assert_eq!(artist_code.as_slice(), crate::gd::AUDIO_FIND_SONG_TEXT_CODE);
        let story_save_code = read_bytes(
            base + crate::gd::STORY_AUTOSAVE_REQ,
            crate::gd::STORY_AUTOSAVE_REQ_CODE.len(),
        )
        .expect("story autosave request prologue readable");
        assert_eq!(story_save_code.as_slice(), crate::gd::STORY_AUTOSAVE_REQ_CODE);
        let begin_wrap_code = read_bytes(
            base + crate::gd::BEGIN_SAVE_WRAPPER,
            crate::gd::BEGIN_SAVE_WRAPPER_CODE.len(),
        )
        .expect("begin save wrapper prologue readable");
        assert_eq!(begin_wrap_code.as_slice(), crate::gd::BEGIN_SAVE_WRAPPER_CODE);
        let begin_inner_code = read_bytes(
            base + crate::gd::BEGIN_SAVE_INNER,
            crate::gd::BEGIN_SAVE_INNER_CODE.len(),
        )
        .expect("begin save inner prologue readable");
        assert_eq!(begin_inner_code.as_slice(), crate::gd::BEGIN_SAVE_INNER_CODE);
        let enum_code = read_bytes(
            base + crate::gd::SAVE_ENUMERATE_REQ,
            crate::gd::SAVE_ENUMERATE_REQ_CODE.len(),
        )
        .expect("save enumerate prologue readable");
        assert_eq!(enum_code.as_slice(), crate::gd::SAVE_ENUMERATE_REQ_CODE);
        let title_code = read_bytes(
            base + crate::gd::FORMAT_SLOT_TITLE,
            crate::gd::FORMAT_SLOT_TITLE_CODE.len(),
        )
        .expect("format slot title prologue readable");
        assert_eq!(title_code.as_slice(), crate::gd::FORMAT_SLOT_TITLE_CODE);
        let load_code = read_bytes(
            base + crate::gd::START_LOAD_SAVE,
            crate::gd::START_LOAD_SAVE_CODE.len(),
        )
        .expect("start load save prologue readable");
        assert_eq!(load_code.as_slice(), crate::gd::START_LOAD_SAVE_CODE);
        unsafe { FreeLibrary(h) };
    }
}
