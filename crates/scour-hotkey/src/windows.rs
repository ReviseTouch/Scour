//! Windows: the key is held by Scour itself, a small listener in the session
//! ([`listen`]), and a file says which (`%APPDATA%\Scour\hotkey`).
//!
//! It was the Start menu shortcut's own, which Explorer registers: nothing of
//! Scour's had to run, but Explorer started Scour three seconds after the key
//! was pressed, every time (3,036–3,057 ms on a Windows 11 notebook, 29
//! November), where the window itself is up in 50–100 ms. A key on the
//! shortcut is Explorer's to hold, so the listener moves it to the file and
//! takes it off the shortcut. Ctrl, Alt and Shift only: the Windows key is
//! the shell's.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
    STGM_READWRITE,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, ShellLink,
};
use windows::core::{HSTRING, Interface};

use crate::hotkey::Error;
use crate::key::Key;

/// The Start menu entry `scour-gui --install` writes, and this writes if
/// nothing has.
fn shortcut() -> Result<PathBuf, Error> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Start Menu\Programs\Scour.lnk"))
        .ok_or_else(|| Error::Tool("APPDATA is not set".to_owned()))
}

fn tool(e: windows::core::Error) -> Error {
    Error::Tool(format!("Start menu shortcut: {e}"))
}

/// The shortcut, loaded when it is there. `None` when it is not.
fn open(at: &Path) -> Result<Option<(IShellLinkW, IPersistFile)>, Error> {
    // SAFETY: COM on this thread, one object, released when it drops.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(tool)?;
        let file: IPersistFile = link.cast().map_err(tool)?;
        if !at.is_file() {
            return Ok(None);
        }
        file.Load(&HSTRING::from(at.as_os_str()), STGM_READWRITE)
            .map_err(tool)?;
        Ok(Some((link, file)))
    }
}

/// The file the key is kept in: one line, its name; empty for none.
fn kept() -> Result<PathBuf, Error> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join(r"Scour\hotkey"))
        .ok_or_else(|| Error::Tool("APPDATA is not set".to_owned()))
}

/// Set when the key changes: the listener reads the file again.
const CHANGED: &str = r"Local\ScourKeyChanged";
/// Set to make the listener leave: a move or an uninstall is about to take
/// its program away.
const QUIT: &str = r"Local\ScourKeyQuit";
/// Held by the one listener.
pub const LISTENING: &str = r"Local\ScourKeys";

/// The key: the file's once Scour holds it, the shortcut's before that.
pub fn current() -> Result<Option<Key>, Error> {
    let file = kept()?;
    match std::fs::read_to_string(&file) {
        Ok(text) => {
            let text = text.trim();
            if text.is_empty() {
                return Ok(None);
            }
            return match Key::parse(text) {
                Ok(key) if key.windows().is_some() => Ok(Some(key)),
                _ => Err(Error::Unreadable(text.to_owned())),
            };
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Error::Tool(format!("{}: {e}", file.display()))),
    }
    on_shortcut()
}

fn on_shortcut() -> Result<Option<Key>, Error> {
    let Some((link, _)) = open(&shortcut()?)? else {
        return Ok(None);
    };
    // SAFETY: a getter on an object this function owns.
    let word = unsafe { link.GetHotkey() }.map_err(tool)?;
    if word == 0 {
        return Ok(None);
    }
    Key::from_windows(word)
        .map(Some)
        .ok_or_else(|| Error::Unreadable(format!("{word:#06x}")))
}

/// Write `key` on the shortcut, making the shortcut — to `target`, the window
/// beside this program — when a copy unpacked from a zip has none yet.
pub fn bind(key: &Key, target: &Path) -> Result<(), Error> {
    key.windows()
        .ok_or(Error::Refused(crate::hotkey::WINDOWS_REFUSED))?;
    keep(&key.to_string())?;
    // The shortcut stays, for the Start menu, without a key Explorer would hold.
    set(0, Some(target))?;
    signal(CHANGED);
    Ok(())
}

pub fn clear() -> Result<(), Error> {
    keep("")?;
    set(0, None)?;
    signal(CHANGED);
    Ok(())
}

fn keep(text: &str) -> Result<(), Error> {
    let file = kept()?;
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&file, text).map_err(|e| Error::Tool(format!("{}: {e}", file.display())))
}

/// The key on the shortcut moved into the file, once: Explorer holds a
/// shortcut's key, and lets it go when told the shortcut changed.
fn take_over() {
    let Ok(file) = kept() else { return };
    if file.exists() {
        return;
    }
    let Ok(on) = on_shortcut() else { return };
    if keep(&on.as_ref().map(Key::to_string).unwrap_or_default()).is_ok() && on.is_some() {
        let _ = set(0, None);
    }
}

fn signal(name: &str) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    // SAFETY: a named event opened, set and closed here; none is no listener.
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// Whether a listener holds the key now.
pub fn listening() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    // SAFETY: a named mutex opened only to see that it is there, and closed.
    unsafe {
        match OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            &HSTRING::from(LISTENING),
        ) {
            Ok(m) => {
                let _ = CloseHandle(m);
                true
            }
            Err(_) => false,
        }
    }
}

/// Tell the listener to leave, and wait up to three seconds for it to: its
/// program is about to be moved or taken away.
pub fn stop_listening() {
    signal(QUIT);
    for _ in 0..60 {
        if !listening() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Hold the key the file names and call `open` each time it is pressed. The
/// one listener: a second returns at once. Waits on nothing but the key and
/// the two events, so idle it costs no wake at all; while a key will not
/// register — Explorer letting go of the shortcut's a moment late — it tries
/// again every two seconds.
pub fn listen(mut open: impl FnMut()) {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, ResetEvent};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
        UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, WM_HOTKEY, WM_QUIT,
    };
    // SAFETY: Win32 calls on this thread, which owns the queue the key's
    // messages arrive on; the handles live as long as the process.
    unsafe {
        let Ok(_held) = CreateMutexW(None, true, &HSTRING::from(LISTENING)) else {
            return;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        take_over();
        let (Ok(changed), Ok(quit)) = (
            CreateEventW(None, false, false, &HSTRING::from(CHANGED)),
            CreateEventW(None, false, false, &HSTRING::from(QUIT)),
        ) else {
            return;
        };
        // A leave asked of an earlier listener is not this one's.
        let _ = ResetEvent(quit);
        let mut held: Option<Key> = None;
        let mut registered = false;
        loop {
            let wanted = current().ok().flatten();
            if wanted != held || (!registered && wanted.is_some()) {
                if registered {
                    let _ = UnregisterHotKey(None, 1);
                    registered = false;
                }
                if let Some(word) = wanted.as_ref().and_then(Key::windows) {
                    let flags = word >> 8;
                    let mut mods = MOD_NOREPEAT;
                    if flags & 0x04 != 0 {
                        mods |= MOD_ALT;
                    }
                    if flags & 0x02 != 0 {
                        mods |= MOD_CONTROL;
                    }
                    if flags & 0x01 != 0 {
                        mods |= MOD_SHIFT;
                    }
                    let mods: HOT_KEY_MODIFIERS = mods;
                    registered = RegisterHotKey(None, 1, mods, u32::from(word & 0xFF)).is_ok();
                }
                held = wanted;
            }
            let wait = if registered || held.is_none() {
                INFINITE
            } else {
                2000
            };
            let woke = MsgWaitForMultipleObjects(Some(&[changed, quit]), false, wait, QS_ALLINPUT);
            if woke.0 == WAIT_OBJECT_0.0 + 1 {
                return;
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_HOTKEY => open(),
                    WM_QUIT => return,
                    _ => {}
                }
            }
        }
    }
}

fn set(word: u16, target: Option<&Path>) -> Result<(), Error> {
    let at = shortcut()?;
    let (link, file) = match (open(&at)?, target) {
        (Some(both), _) => both,
        // Nothing to clear a key from.
        (None, None) => return Ok(()),
        (None, Some(target)) => {
            if let Some(dir) = at.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // SAFETY: as in `open`; the strings outlive the calls.
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(tool)?;
                link.SetPath(&HSTRING::from(target.as_os_str()))
                    .map_err(tool)?;
                if let Some(dir) = target.parent() {
                    link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                        .map_err(tool)?;
                }
                link.SetDescription(&HSTRING::from("Scour: find any file"))
                    .map_err(tool)?;
                let file: IPersistFile = link.cast().map_err(tool)?;
                (link, file)
            }
        }
    };
    let path = HSTRING::from(at.as_os_str());
    // SAFETY: the object is this function's; the path outlives both calls, and
    // the notification only names it.
    unsafe {
        link.SetHotkey(word).map_err(tool)?;
        file.Save(&path, true).map_err(tool)?;
        // Explorer reads a shortcut's key when it is told the file changed.
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW,
            Some(path.as_ptr().cast()),
            None,
        );
    }
    Ok(())
}
