//! A Mac: the key is registered by Scour's window, which stays running
//! once opened — at login too, when Scour starts at login — through Carbon's
//! hot keys, the one global key a program needs no permission for. Carbon
//! delivers a hot key to an application's main event loop, and the keyboard
//! layout, which says where a punctuation mark is, is asked on the main
//! thread: [`Held`] is called there.

use std::ffi::c_void;
use std::path::Path;

use crate::key::Key;

#[repr(C)]
#[derive(Clone, Copy)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

type Handler = extern "C" fn(call: *mut c_void, event: *mut c_void, data: *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        types: usize,
        list: *const EventType,
        data: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut c_void;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut c_void;
    fn TISGetInputSourceProperty(source: *mut c_void, key: *const c_void) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        code: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        most: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(cf: *const c_void);
}

/// `'keyb'` and `kEventHotKeyPressed`.
const KEYBOARD: u32 = 0x6b65_7962;
const HOT_KEY_PRESSED: u32 = 5;
/// `'Scou'`.
const SIGNATURE: u32 = 0x5363_6f75;
/// Carbon's Shift, and the same bit as `UCKeyTranslate` takes it.
const SHIFT: u32 = 0x0200;

/// The key code that types `c` on the keyboard layout in use, and whether
/// Shift has to be held for it: on a Turkish keyboard `"` is the key left of
/// 1, on an American one Shift and the key left of Return. A layout that
/// types no letters — an input method — is asked through the one it types
/// them with.
///
/// # Safety
/// On the main thread: the text input sources are the main thread's.
unsafe fn typing(c: char) -> Option<(u32, bool)> {
    // SAFETY: each source is a Copy, released below; the layout data is the
    // source's own and read while the source is held.
    unsafe {
        for copy in [
            TISCopyCurrentKeyboardLayoutInputSource as unsafe extern "C" fn() -> *mut c_void,
            TISCopyCurrentASCIICapableKeyboardLayoutInputSource,
        ] {
            let source = copy();
            if source.is_null() {
                continue;
            }
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            let found = if data.is_null() {
                None
            } else {
                find(CFDataGetBytePtr(data), c)
            };
            CFRelease(source);
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

/// # Safety
/// `layout` is a `UCKeyboardLayout`, alive for the call.
unsafe fn find(layout: *const u8, c: char) -> Option<(u32, bool)> {
    let want = u16::try_from(u32::from(c)).ok()?;
    // SAFETY: `layout` is the caller's; every out pointer is a local.
    let keyboard = u32::from(unsafe { LMGetKbdType() });
    for shift in [false, true] {
        for code in 0..128u16 {
            let (mut dead, mut length, mut text) = (0u32, 0usize, [0u16; 4]);
            // Down, and with dead keys typing themselves: on some layouts `"` is one.
            let status = unsafe {
                UCKeyTranslate(
                    layout,
                    code,
                    0,
                    if shift { SHIFT >> 8 } else { 0 },
                    keyboard,
                    1,
                    &mut dead,
                    text.len(),
                    &mut length,
                    text.as_mut_ptr(),
                )
            };
            if status == 0 && length == 1 && text[0] == want {
                return Some((u32::from(code), shift));
            }
        }
    }
    None
}

/// What `key` is registered as on this keyboard: its code and modifiers.
/// A mark is looked up in the layout each time, so a layout switched to is
/// the one the key follows.
///
/// # Safety
/// On the main thread, as [`typing`].
unsafe fn registered_as(key: &Key) -> Option<(u32, u32)> {
    if let Some(coded) = key.mac() {
        return Some(coded);
    }
    let (mods, c) = key.mac_char()?;
    // SAFETY: the caller's thread is the main one.
    let (code, shift) = unsafe { typing(c) }?;
    Some((code, if shift { mods | SHIFT } else { mods }))
}

/// What a press does: set once, by the process that holds the key.
static ON_PRESS: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    if let Some(open) = ON_PRESS.get() {
        // Not across Carbon's frames: a panic stops here.
        let _ = std::panic::catch_unwind(open);
    }
    0
}

/// The key this process holds: what was asked for, what it was registered as
/// and Carbon's handle, so neither is asked of Carbon again.
#[derive(Debug, Default)]
pub struct Held {
    key: Option<(Key, Option<(u32, u32)>, *mut c_void)>,
    installed: bool,
}

impl Held {
    /// Hold the key `file` names, and call `open` at each press. Called
    /// again every second or so: the file and the keyboard layout are read
    /// each time, so a key chosen in a face, or a layout switched to, is the
    /// key at once. The first `open` given is the one called.
    ///
    /// On the main thread of a running AppKit application — Scour's window.
    /// Carbon hands a hot key to an application's event loop and to nothing
    /// else: a plain process, the service among them, registers it and is
    /// never told of a press.
    pub fn hold(&mut self, file: &Path, open: fn()) {
        let _ = ON_PRESS.set(open);
        // SAFETY: Carbon's event calls, on the main thread the caller is on;
        // every pointer handed over outlives the call it is handed to, and
        // the handler is a function, which lives as long as the process.
        unsafe {
            if !self.installed {
                let on = EventType {
                    class: KEYBOARD,
                    kind: HOT_KEY_PRESSED,
                };
                self.installed = InstallEventHandler(
                    GetApplicationEventTarget(),
                    pressed,
                    1,
                    &on,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0;
                if !self.installed {
                    return;
                }
            }
            let wanted = crate::kept::current(file).ok().flatten().map(|key| {
                let at = registered_as(&key);
                (key, at)
            });
            let unchanged = match (&wanted, &self.key) {
                (Some((key, at)), Some((k, a, _))) => key == k && at == a,
                (None, None) => true,
                _ => false,
            };
            if unchanged {
                return;
            }
            if let Some((_, _, registered)) = self.key.take()
                && !registered.is_null()
            {
                UnregisterEventHotKey(registered);
            }
            let Some((key, at)) = wanted else { return };
            let mut registered = std::ptr::null_mut();
            // Said once a change: a key that does nothing is otherwise a
            // silence nobody can read.
            match at {
                None => eprintln!("scour-gui: no key on this keyboard is {key}"),
                Some((code, modifiers)) => {
                    let id = HotKeyId {
                        signature: SIGNATURE,
                        id: 1,
                    };
                    match RegisterEventHotKey(
                        code,
                        modifiers,
                        id,
                        GetApplicationEventTarget(),
                        0,
                        &mut registered,
                    ) {
                        0 => eprintln!(
                            "scour-gui: {key} opens Scour (key code {code}, modifiers {modifiers:#06x})"
                        ),
                        e => eprintln!("scour-gui: {key} could not be held ({e})"),
                    }
                }
            }
            self.key = Some((key, at, registered));
        }
    }
}
