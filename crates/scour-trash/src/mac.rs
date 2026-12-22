//! A Mac's own trash, through `NSFileManager`: the Trash in the Dock, from
//! which Finder's Put Back returns the file. The freedesktop specification
//! the rest of this crate follows would put it in `~/.local/share/Trash`,
//! where nothing on a Mac ever looks.

use std::ffi::{CStr, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::Error;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const c_void,
        buffer: *const u8,
        length: isize,
        is_directory: u8,
    ) -> *const c_void;
    fn CFURLGetFileSystemRepresentation(
        url: *const c_void,
        resolve_against_base: u8,
        buffer: *mut u8,
        max_length: isize,
    ) -> u8;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_getClass(name: *const c_char) -> *const c_void;
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
}

/// `NSFileNoSuchFileError`, in `NSCocoaErrorDomain`.
const NO_SUCH_FILE: isize = 4;

pub(crate) fn trash(path: &Path) -> Result<PathBuf, Error> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if path.file_name().is_none() {
        return Err(Error::Unnamed(path));
    }
    let meta = std::fs::symlink_metadata(&path).map_err(|_| Error::Missing(path.clone()))?;
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: each message is sent through `objc_msgSend` cast to the exact C
    // signature of its method, with pointers that are live for the call; the
    // URL made here is released, and what AppKit hands back is autoreleased
    // into the pool popped below.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let out = (|| {
            let url = CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                u8::from(meta.is_dir()),
            );
            if url.is_null() {
                return Err(Error::Missing(path.clone()));
            }
            let id0: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void =
                std::mem::transmute(objc_msgSend as *const c_void);
            let put: unsafe extern "C" fn(
                *const c_void,
                *const c_void,
                *const c_void,
                *mut *const c_void,
                *mut *const c_void,
            ) -> i8 = std::mem::transmute(objc_msgSend as *const c_void);
            let manager = id0(
                objc_getClass(c"NSFileManager".as_ptr()),
                sel_registerName(c"defaultManager".as_ptr()),
            );
            let mut landed: *const c_void = std::ptr::null();
            let mut error: *const c_void = std::ptr::null();
            let ok = !manager.is_null()
                && put(
                    manager,
                    sel_registerName(c"trashItemAtURL:resultingItemURL:error:".as_ptr()),
                    url,
                    &mut landed,
                    &mut error,
                ) != 0;
            CFRelease(url);
            if !ok {
                return Err(refused(&path, error));
            }
            // The URL is toll-free an `NSURL`; the path is read back off it.
            let mut buf = vec![0u8; 4096];
            if landed.is_null()
                || CFURLGetFileSystemRepresentation(landed, 1, buf.as_mut_ptr(), buf.len() as isize)
                    == 0
            {
                return Ok(PathBuf::new());
            }
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            Ok(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..end])))
        })();
        objc_autoreleasePoolPop(pool);
        out
    }
}

/// What the `NSError` says, in the person's language, as an error of ours.
///
/// # Safety
/// `error` is null or an `NSError` alive in the current autorelease pool.
unsafe fn refused(path: &Path, error: *const c_void) -> Error {
    if error.is_null() {
        return Error::NoTrash(path.to_owned());
    }
    // SAFETY: the casts match `-code` (NSInteger) and `-localizedDescription`
    // then `-UTF8String`; the string lives as long as the pool.
    unsafe {
        let code: unsafe extern "C" fn(*const c_void, *const c_void) -> isize =
            std::mem::transmute(objc_msgSend as *const c_void);
        let id0: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let chars: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const c_void);
        if code(error, sel_registerName(c"code".as_ptr())) == NO_SUCH_FILE {
            return Error::Missing(path.to_owned());
        }
        let said = id0(error, sel_registerName(c"localizedDescription".as_ptr()));
        let text = if said.is_null() {
            std::ptr::null()
        } else {
            chars(said, sel_registerName(c"UTF8String".as_ptr()))
        };
        if text.is_null() {
            return Error::NoTrash(path.to_owned());
        }
        Error::Io(std::io::Error::other(
            CStr::from_ptr(text).to_string_lossy().into_owned(),
        ))
    }
}
