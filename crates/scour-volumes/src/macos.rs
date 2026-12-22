//! What a Mac says about itself: `getfsstat` for the mounts, Disk Arbitration
//! for the device under each.

use std::ffi::{CStr, CString, c_char, c_void};

use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use core_foundation_sys::number::{CFBooleanGetTypeID, CFBooleanGetValue};
use core_foundation_sys::string::{
    CFStringGetCString, CFStringGetLength, CFStringGetMaximumSizeForEncoding, CFStringGetTypeID,
    CFStringRef, kCFStringEncodingUTF8,
};
use core_foundation_sys::uuid::{CFUUIDCreateString, CFUUIDGetTypeID};

use crate::mac::{MacDisk, MacMount, mac_volumes};
use crate::volume::Volume;

#[allow(non_upper_case_globals)]
#[link(name = "DiskArbitration", kind = "framework")]
unsafe extern "C" {
    fn DASessionCreate(allocator: *const c_void) -> CFTypeRef;
    fn DADiskCreateFromBSDName(
        allocator: *const c_void,
        session: CFTypeRef,
        name: *const c_char,
    ) -> CFTypeRef;
    fn DADiskCopyDescription(disk: CFTypeRef) -> CFDictionaryRef;
    static kDADiskDescriptionVolumeUUIDKey: CFStringRef;
    static kDADiskDescriptionVolumeNameKey: CFStringRef;
    static kDADiskDescriptionDeviceInternalKey: CFStringRef;
    static kDADiskDescriptionDeviceModelKey: CFStringRef;
    static kDADiskDescriptionDeviceProtocolKey: CFStringRef;
    static kDADiskDescriptionMediaRemovableKey: CFStringRef;
    static kDADiskDescriptionMediaKindKey: CFStringRef;
}

/// A Core Foundation object this file made, let go of when it goes.
struct Held(CFTypeRef);

impl Held {
    fn new(object: CFTypeRef) -> Option<Held> {
        (!object.is_null()).then_some(Held(object))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made by a call that hands its result over, and released once.
        unsafe { CFRelease(self.0) }
    }
}

/// Every volume mounted now, or `None` when the machine did not answer.
pub fn look() -> Option<Vec<Volume>> {
    let mounts = mounts()?;
    // SAFETY: the default allocator, and a session of this call's own.
    let session = Held::new(unsafe { DASessionCreate(kCFAllocatorDefault) });
    let disk = |from: &str| {
        session
            .as_ref()
            .and_then(|s| described(s, from))
            .unwrap_or_default()
    };
    Some(mac_volumes(&mounts, &disk))
}

/// The mount table, from what the kernel has at hand: a server that does not
/// answer holds nobody up.
fn mounts() -> Option<Vec<MacMount>> {
    // SAFETY: with no buffer it only counts.
    let n = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    // A few more than there were, for one that comes in between.
    let room = usize::try_from(n).ok().filter(|n| *n > 0)? + 8;
    let mut table: Vec<libc::statfs> = Vec::with_capacity(room);
    let bytes = libc::c_int::try_from(room * size_of::<libc::statfs>()).ok()?;
    // SAFETY: room for `bytes`, of which it fills whole entries and says how
    // many; that many are then there.
    let got = unsafe { libc::getfsstat(table.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    let got = usize::try_from(got).ok().filter(|n| *n > 0)?;
    unsafe { table.set_len(got.min(room)) };
    Some(table.iter().map(mount).collect())
}

fn mount(s: &libc::statfs) -> MacMount {
    let has = |flag: libc::c_int| s.f_flags & flag as u32 != 0;
    let (size, free) = space_of(s);
    MacMount {
        from: text(&s.f_mntfromname),
        at: text(&s.f_mntonname),
        fs: text(&s.f_fstypename),
        browse: !has(libc::MNT_DONTBROWSE),
        read_only: has(libc::MNT_RDONLY),
        local: has(libc::MNT_LOCAL),
        size,
        free,
    }
}

fn space_of(s: &libc::statfs) -> (u64, u64) {
    let block = u64::from(s.f_bsize);
    (
        s.f_blocks.saturating_mul(block),
        s.f_bavail.saturating_mul(block),
    )
}

/// What may still be written at `at`; zero where it cannot be asked.
pub fn free(at: &str) -> u64 {
    let Ok(path) = CString::new(at) else {
        return 0;
    };
    let mut s = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a path ending in a nul and room for one answer, read only when
    // the call says it was filled in.
    if unsafe { libc::statfs(path.as_ptr(), s.as_mut_ptr()) } != 0 {
        return 0;
    }
    space_of(&unsafe { s.assume_init() }).1
}

fn text(field: &[c_char]) -> String {
    let bytes: Vec<u8> = field
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Disk Arbitration's description of a mounted device.
fn described(session: &Held, from: &str) -> Option<MacDisk> {
    let name = CString::new(from.strip_prefix("/dev/")?).ok()?;
    // SAFETY: a live session and a name ending in a nul; both objects made here
    // are let go of here, and what is read out of the description is copied
    // before that.
    unsafe {
        let disk = Held::new(DADiskCreateFromBSDName(
            kCFAllocatorDefault,
            session.0,
            name.as_ptr(),
        ))?;
        let about = Held::new(DADiskCopyDescription(disk.0).cast())?;
        let get = |key: CFStringRef| CFDictionaryGetValue(about.0.cast(), key.cast());
        let said = |key: CFStringRef| string(get(key)).unwrap_or_default();
        let media = said(kDADiskDescriptionMediaKindKey);
        Some(MacDisk {
            uuid: uuid(get(kDADiskDescriptionVolumeUUIDKey)),
            label: string(get(kDADiskDescriptionVolumeNameKey)),
            built_in: yes(get(kDADiskDescriptionDeviceInternalKey))
                && !yes(get(kDADiskDescriptionMediaRemovableKey)),
            image: said(kDADiskDescriptionDeviceProtocolKey) == "Virtual Interface"
                || said(kDADiskDescriptionDeviceModelKey) == "Disk Image",
            disc: matches!(media.as_str(), "IOCDMedia" | "IODVDMedia" | "IOBDMedia"),
        })
    }
}

/// # Safety
/// `object` is null or a live Core Foundation object, as for the two below.
unsafe fn yes(object: CFTypeRef) -> bool {
    unsafe {
        !object.is_null()
            && CFGetTypeID(object) == CFBooleanGetTypeID()
            && CFBooleanGetValue(object.cast())
    }
}

unsafe fn string(object: CFTypeRef) -> Option<String> {
    unsafe {
        if object.is_null() || CFGetTypeID(object) != CFStringGetTypeID() {
            return None;
        }
        let s: CFStringRef = object.cast();
        let room = CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), kCFStringEncodingUTF8);
        let mut buf = vec![0 as c_char; usize::try_from(room).ok()? + 1];
        let len = buf.len().try_into().ok()?;
        (CFStringGetCString(s, buf.as_mut_ptr(), len, kCFStringEncodingUTF8) != 0)
            .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }
}

unsafe fn uuid(object: CFTypeRef) -> Option<String> {
    unsafe {
        if object.is_null() || CFGetTypeID(object) != CFUUIDGetTypeID() {
            return None;
        }
        let text = Held::new(CFUUIDCreateString(kCFAllocatorDefault, object.cast()).cast())?;
        string(text.0)
    }
}
