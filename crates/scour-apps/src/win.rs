//! Windows: the shell's own list of applications, `shell:AppsFolder` — what
//! the Start menu lists, shortcuts and Store apps together, named as the Start
//! menu names them — and everything started through the shell, so SmartScreen
//! and the mark on downloaded files are asked as a double-click asks them.

use super::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, PWSTR};

pub(crate) fn installed() -> Vec<App> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(folder) =
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut one = [None];
            let mut fetched = 0u32;
            if items.Next(&mut one, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (Some(name), Some(parsing)) = (
                shown(&item, SIGDN_NORMALDISPLAY),
                shown(&item, SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            // A packaged app's AUMID is `Family_hash!App`.
            let from = if parsing.contains('!') {
                From::Store
            } else {
                From::Installed
            };
            let file = parsing.rsplit('\\').next().unwrap_or(&parsing).to_owned();
            out.push(App {
                id: parsing.clone(),
                name,
                generic: String::new(),
                also: vec![file],
                icon: String::new(),
                from,
                path: PathBuf::from(&parsing),
                actions: Vec::new(),
                start: Start::Packaged(parsing),
            });
        }
    }
    out
}

unsafe fn shown(item: &IShellItem, how: SIGDN) -> Option<String> {
    unsafe {
        let p: PWSTR = item.GetDisplayName(how).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty())
    }
}

/// The Start menu folders, whose change adds or removes an application.
pub(crate) fn watched() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Some(v) = std::env::var_os(var) {
            out.push(PathBuf::from(v).join(r"Microsoft\Windows\Start Menu\Programs"));
        }
    }
    out
}

pub(crate) fn runs(path: &Path, file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    (lower.ends_with(".exe") || lower.ends_with(".lnk")) && path.is_file()
}

/// The program's own description, `FileDescription` in its version resource:
/// what Task Manager calls it.
pub(crate) fn described(path: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    let name = HSTRING::from(path.as_os_str());
    unsafe {
        let size = GetFileVersionInfoSizeW(&name, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&name, None, size, data.as_mut_ptr().cast()).ok()?;
        let mut at = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(
            data.as_ptr().cast(),
            &HSTRING::from(r"\VarFileInfo\Translation"),
            &mut at,
            &mut len,
        )
        .as_bool()
            || len < 4
        {
            return None;
        }
        let pair = *(at as *const [u16; 2]);
        let key = format!(
            r"\StringFileInfo\{:04x}{:04x}\FileDescription",
            pair[0], pair[1]
        );
        let mut text = std::ptr::null_mut();
        if !VerQueryValueW(
            data.as_ptr().cast(),
            &HSTRING::from(key),
            &mut text,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let words = std::slice::from_raw_parts(text as *const u16, len as usize);
        let s = String::from_utf16_lossy(words);
        let s = s.trim_end_matches('\0').trim().to_owned();
        (!s.is_empty()).then_some(s)
    }
}

pub(crate) fn start(how: &Start, _id: &str) -> std::io::Result<()> {
    let (file, dir) = match how {
        Start::Packaged(parsing) => (format!(r"shell:AppsFolder\{parsing}"), None),
        Start::File(path) => (
            path.to_string_lossy().into_owned(),
            path.parent().map(|d| d.to_string_lossy().into_owned()),
        ),
        Start::Words { .. } => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "a desktop entry",
            ));
        }
    };
    let file = HSTRING::from(file);
    let dir = dir.map(HSTRING::from);
    let verb = HSTRING::from("open");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| std::io::Error::other(e.message()))
}
