//! A Mac's pasteboard, asked through AppKit: text as a string, and files as
//! file URLs, which is what Finder pastes as the files themselves. `pbcopy`
//! would need no linking, but it takes text alone, and reads it in the
//! locale's encoding — which a program started from the Dock does not have.

use std::ffi::{c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::Error;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: u8;
    fn CFStringCreateWithBytes(
        allocator: *const c_void,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        is_external: u8,
    ) -> *const c_void;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const c_void,
        buffer: *const u8,
        length: isize,
        is_directory: u8,
    ) -> *const c_void;
    fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSPasteboardTypeString: *const c_void;
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_getClass(name: *const c_char) -> *const c_void;
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
}

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

pub(super) fn text(s: &str) -> Result<(), Error> {
    // SAFETY: the string is made from bytes that outlive the call and released
    // after the pasteboard has copied it; the message's cast matches
    // `-setString:forType:`.
    unsafe {
        let string =
            CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0);
        if string.is_null() {
            return Err(refused());
        }
        let set: unsafe extern "C" fn(
            *const c_void,
            *const c_void,
            *const c_void,
            *const c_void,
        ) -> i8 = std::mem::transmute(objc_msgSend as *const c_void);
        let put = emptied(|board| {
            set(
                board,
                sel_registerName(c"setString:forType:".as_ptr()),
                string,
                NSPasteboardTypeString,
            ) != 0
        });
        CFRelease(string);
        put
    }
}

pub(super) fn files(paths: &[&Path]) -> Result<(), Error> {
    // SAFETY: every URL made here is held by the array and released after it;
    // the array is released once the pasteboard has written it; the cast
    // matches `-writeObjects:`.
    unsafe {
        let urls: Vec<*const c_void> = paths
            .iter()
            .filter_map(|p| {
                let bytes = p.as_os_str().as_bytes();
                let url = CFURLCreateFromFileSystemRepresentation(
                    std::ptr::null(),
                    bytes.as_ptr(),
                    bytes.len() as isize,
                    u8::from(p.is_dir()),
                );
                (!url.is_null()).then_some(url)
            })
            .collect();
        if urls.is_empty() {
            return Err(refused());
        }
        let array = CFArrayCreate(
            std::ptr::null(),
            urls.as_ptr(),
            urls.len() as isize,
            (&raw const kCFTypeArrayCallBacks).cast(),
        );
        for url in &urls {
            CFRelease(*url);
        }
        if array.is_null() {
            return Err(refused());
        }
        let write: unsafe extern "C" fn(*const c_void, *const c_void, *const c_void) -> i8 =
            std::mem::transmute(objc_msgSend as *const c_void);
        let put =
            emptied(|board| write(board, sel_registerName(c"writeObjects:".as_ptr()), array) != 0);
        CFRelease(array);
        put
    }
}

/// The general pasteboard, emptied and handed to `put`, inside a pool of its
/// own: nothing here runs on a thread AppKit gave one to.
///
/// # Safety
/// `put` sends only messages whose casts match their methods.
unsafe fn emptied(put: impl FnOnce(*const c_void) -> bool) -> Result<(), Error> {
    // SAFETY: the casts match `+generalPasteboard` and `-clearContents`
    // (which answers an NSInteger); the pool is popped on every path.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let id0: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let clear: unsafe extern "C" fn(*const c_void, *const c_void) -> isize =
            std::mem::transmute(objc_msgSend as *const c_void);
        let board = id0(
            objc_getClass(c"NSPasteboard".as_ptr()),
            sel_registerName(c"generalPasteboard".as_ptr()),
        );
        let done = !board.is_null() && {
            clear(board, sel_registerName(c"clearContents".as_ptr()));
            put(board)
        };
        objc_autoreleasePoolPop(pool);
        if done { Ok(()) } else { Err(refused()) }
    }
}

fn refused() -> Error {
    Error::Io(std::io::Error::other("the pasteboard did not take it"))
}
