//! A Mac: the key is registered by a process that stays — Scour's service,
//! which runs in the person's own session — through Carbon's hot keys, the one
//! global key a program needs no permission for. [`listen`] is that process's
//! main thread from then on: Carbon delivers a hot key to the main event queue,
//! and the keyboard layout, which says where a punctuation mark is, is asked
//! on the main thread.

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
    fn GetEventDispatcherTarget() -> *mut c_void;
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
    fn ReceiveNextEvent(
        types: usize,
        list: *const EventType,
        timeout: f64,
        pull: u8,
        out: *mut *mut c_void,
    ) -> i32;
    fn SendEventToEventTarget(event: *mut c_void, target: *mut c_void) -> i32;
    fn ReleaseEvent(event: *mut c_void);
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
/// `eventLoopTimedOutErr`: a second passed and nothing happened.
const TIMED_OUT: i32 = -9875;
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

static PRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    PRESSED.store(true, std::sync::atomic::Ordering::Relaxed);
    0
}

/// Hold the key `file` names and call `open` each time it is pressed; the file
/// is read again every second, so a key chosen in a face is the key at once.
/// Returns only if this process has no event queue to wait on — started
/// outside a session — and then at once.
pub fn listen(file: &Path, mut open: impl FnMut()) {
    let on = EventType {
        class: KEYBOARD,
        kind: HOT_KEY_PRESSED,
    };
    // SAFETY: Carbon's event calls, on the thread that goes on to wait on its
    // queue; every pointer handed over outlives the call it is handed to, and
    // the handler is a function, which lives as long as the process.
    unsafe {
        let installed = InstallEventHandler(
            GetApplicationEventTarget(),
            pressed,
            1,
            &on,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if installed != 0 {
            return;
        }
        // The key, what it was registered as, and Carbon's handle: what was
        // asked for and what was held, so neither is asked of Carbon again.
        let mut held: Option<(Key, Option<(u32, u32)>, *mut c_void)> = None;
        loop {
            let wanted = crate::kept::current(file).ok().flatten();
            let wanted = wanted.map(|key| {
                let at = registered_as(&key);
                (key, at)
            });
            let unchanged = match (&wanted, &held) {
                (Some((key, at)), Some((k, a, _))) => key == k && at == a,
                (None, None) => true,
                _ => false,
            };
            if !unchanged {
                if let Some((_, _, registered)) = held.take()
                    && !registered.is_null()
                {
                    UnregisterEventHotKey(registered);
                }
                if let Some((key, at)) = wanted {
                    let mut registered = std::ptr::null_mut();
                    // Said once a change, in the service's log: a key that
                    // does nothing is otherwise a silence nobody can read.
                    match at {
                        None => eprintln!("scourd: no key on this keyboard is {key}"),
                        Some((code, modifiers)) => {
                            let id = HotKeyId {
                                signature: SIGNATURE,
                                id: 1,
                            };
                            let target = GetApplicationEventTarget();
                            match RegisterEventHotKey(
                                code,
                                modifiers,
                                id,
                                target,
                                0,
                                &mut registered,
                            ) {
                                0 => eprintln!(
                                    "scourd: {key} opens Scour (key code {code}, modifiers {modifiers:#06x})"
                                ),
                                e => eprintln!("scourd: {key} could not be held ({e})"),
                            }
                        }
                    }
                    held = Some((key, at, registered));
                }
            }
            let mut event = std::ptr::null_mut();
            match ReceiveNextEvent(0, std::ptr::null(), 1.0, 1, &mut event) {
                0 => {
                    SendEventToEventTarget(event, GetEventDispatcherTarget());
                    ReleaseEvent(event);
                }
                TIMED_OUT => {}
                // No queue to wait on: not a second's wait, so not a loop.
                _ => return,
            }
            if PRESSED.swap(false, std::sync::atomic::Ordering::Relaxed) {
                open();
            }
        }
    }
}
