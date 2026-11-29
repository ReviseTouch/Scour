//! Windows: the key is held by Scour itself, a small listener in the session
//! ([`listen`]), and a file says which (`%APPDATA%\Scour\hotkey`).
//!
//! It was the Start menu shortcut's own, which Explorer registers: nothing of
//! Scour's had to run, but Explorer started Scour three seconds after the key
//! was pressed, every time (3,036–3,057 ms on a Windows 11 notebook, 29
//! November), where the window itself is up in 50–100 ms. A key on the
//! shortcut is Explorer's to hold, so the listener moves it to the file and
//! takes it off the shortcut. Ctrl, Alt and Shift with a key — one of them
//! is enough, `ctrl+"` among them — are registered as a hot key. The Windows key with one other — Win+F, as on Linux — Explorer
//! keeps for itself, so the listener catches that with a keyboard hook, as
//! AutoHotkey does.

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
                Ok(key) if key.windows_held() => Ok(Some(key)),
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
    if !key.windows_held() {
        return Err(Error::Refused(crate::hotkey::WINDOWS_REFUSED));
    }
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

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// The other key of a Windows-key combination the hook holds; 0 for none.
static HOOKED: AtomicU32 = AtomicU32::new(0);
/// Whether a Windows key is down, and the held key with it.
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static KEY_DOWN: AtomicBool = AtomicBool::new(false);
/// Set by the hook, taken by the listener's loop.
static PRESSED: AtomicBool = AtomicBool::new(false);

/// Every key passes here: two comparisons, nothing kept, and on to the next
/// hook — except the held key while a Windows key is down and nothing else
/// is, which is swallowed and opens Scour.
unsafe extern "system" fn hooked(
    code: i32,
    w: windows::Win32::Foundation::WPARAM,
    l: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_KEYDOWN, WM_SYSKEYDOWN,
    };
    // SAFETY: for HC_ACTION, `l` is the KBDLLHOOKSTRUCT the system passes.
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if (k.flags & LLKHF_INJECTED).0 == 0 {
                let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let vk = k.vkCode;
                if vk == u32::from(VK_LWIN.0) || vk == u32::from(VK_RWIN.0) {
                    WIN_DOWN.store(down, Relaxed);
                } else if vk != 0 && vk == HOOKED.load(Relaxed) {
                    let others = [VK_CONTROL, VK_MENU, VK_SHIFT]
                        .iter()
                        .any(|m| GetAsyncKeyState(i32::from(m.0)) < 0);
                    if down && WIN_DOWN.load(Relaxed) && !others {
                        if !KEY_DOWN.swap(true, Relaxed) {
                            PRESSED.store(true, Relaxed);
                            mask();
                        }
                        return LRESULT(1);
                    }
                    // The release of a press swallowed above.
                    if !down && KEY_DOWN.swap(false, Relaxed) {
                        return LRESULT(1);
                    }
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// A key Windows does nothing with, pressed and released while the Windows
/// key is down: released after it, the Windows key alone would open the
/// Start menu. AutoHotkey's "menu mask key".
fn mask() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, keybd_event,
    };
    // SAFETY: two synthetic key events; no pointers.
    unsafe {
        keybd_event(0xE8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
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
        let mut hook: Option<windows::Win32::UI::WindowsAndMessaging::HHOOK> = None;
        loop {
            let wanted = current().ok().flatten();
            if wanted != held || (!registered && wanted.is_some()) {
                if registered {
                    let _ = UnregisterHotKey(None, 1);
                    registered = false;
                }
                if let Some(h) = hook.take() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx(h);
                }
                HOOKED.store(0, Relaxed);
                if let Some(vk) = wanted.as_ref().and_then(Key::windows_hooked) {
                    use windows::Win32::Foundation::HINSTANCE;
                    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowsHookExW, WH_KEYBOARD_LL,
                    };
                    HOOKED.store(vk, Relaxed);
                    let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
                    hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hooked), module, 0).ok();
                    registered = hook.is_some();
                }
                if let Some((mods, key)) = wanted.as_ref().and_then(Key::windows_hot) {
                    use windows::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW;
                    let code = match key {
                        crate::key::WinKey::Code(vk) => Some((u32::from(vk), 0)),
                        // The layout in use says which key, and with which shift.
                        crate::key::WinKey::Char(c) => {
                            let scan = VkKeyScanW(c as u16);
                            (scan != -1)
                                .then_some(((scan & 0xFF) as u32, ((scan >> 8) & 0x07) as u32))
                        }
                    };
                    if let Some((vk, shifts)) = code {
                        // VkKeyScan's bits are Shift 1, Ctrl 2, Alt 4.
                        let all = mods
                            | if shifts & 1 != 0 { 4 } else { 0 }
                            | if shifts & 2 != 0 { 2 } else { 0 }
                            | if shifts & 4 != 0 { 1 } else { 0 };
                        let mut flags = MOD_NOREPEAT;
                        if all & 1 != 0 {
                            flags |= MOD_ALT;
                        }
                        if all & 2 != 0 {
                            flags |= MOD_CONTROL;
                        }
                        if all & 4 != 0 {
                            flags |= MOD_SHIFT;
                        }
                        let flags: HOT_KEY_MODIFIERS = flags;
                        registered = RegisterHotKey(None, 1, flags, vk).is_ok();
                    }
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
            // A hook's calls are made while messages are read here.
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_HOTKEY => open(),
                    WM_QUIT => return,
                    _ => {}
                }
            }
            if PRESSED.swap(false, Relaxed) {
                open();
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
