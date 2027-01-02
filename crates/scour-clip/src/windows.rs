//! The clipboard of Windows, asked directly: there is no helper program to ask.
//! Files go on as `CF_HDROP`, which Explorer, a browser and a mail program take.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};

use super::{Error, dropped};

pub(super) fn text(s: &str) -> Result<(), Error> {
    let wide: Vec<u16> = s.encode_utf16().chain([0]).collect();
    put(u32::from(CF_UNICODETEXT), &wide)
}

pub(super) fn files(paths: &[&Path]) -> Result<(), Error> {
    let wide: Vec<Vec<u16>> = paths
        .iter()
        .map(|p| p.as_os_str().encode_wide().collect())
        .collect();
    put(u32::from(CF_HDROP), &dropped(&wide))
}

/// Empty the clipboard and hand it `body` as `format`.
fn put(format: u32, body: &[u16]) -> Result<(), Error> {
    opened()?;
    // SAFETY: the clipboard is this thread's from here to `CloseClipboard`. The
    // block is as long as what is copied into it, and belongs to the system
    // once `SetClipboardData` takes it; when it does not, it is freed here.
    let done = unsafe {
        let size = std::mem::size_of_val(body);
        let block = GlobalAlloc(GMEM_MOVEABLE, size);
        let at = if block.is_null() {
            std::ptr::null_mut()
        } else {
            GlobalLock(block)
        };
        if at.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            std::ptr::copy_nonoverlapping(body.as_ptr().cast::<u8>(), at.cast::<u8>(), size);
            GlobalUnlock(block);
            if EmptyClipboard() != 0 && !SetClipboardData(format, block).is_null() {
                Ok(())
            } else {
                let why = std::io::Error::last_os_error();
                GlobalFree(block);
                Err(why)
            }
        }
    };
    // SAFETY: opened above, by this thread.
    unsafe { CloseClipboard() };
    done.map_err(Error::Io)
}

/// One program holds the clipboard at a time, for a moment: a clipboard
/// history reads it after every copy. Waited for, a fifth of a second at most.
fn opened() -> Result<(), Error> {
    for left in (0..20).rev() {
        // SAFETY: no window is named, so the clipboard is opened for this thread.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return Ok(());
        }
        if left > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Err(Error::Io(std::io::Error::last_os_error()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::DataExchange::GetClipboardData;
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    /// Takes the clipboard of whoever is at the machine, so only when asked for.
    #[test]
    #[ignore = "writes over this session's clipboard"]
    fn what_was_put_on_is_what_another_program_reads() {
        text("kütüphane — “C:\\a b”").expect("text");
        opened().expect("open");
        // SAFETY: a null-terminated block the clipboard owns while it is open.
        let read = unsafe {
            let at = GlobalLock(GetClipboardData(u32::from(CF_UNICODETEXT))).cast::<u16>();
            let len = (0..).take_while(|&i| *at.add(i) != 0).count();
            let read = String::from_utf16_lossy(std::slice::from_raw_parts(at, len));
            CloseClipboard();
            read
        };
        assert_eq!(read, "kütüphane — “C:\\a b”");

        let two = [Path::new(r"C:\Windows"), Path::new(r"C:\ş ğ.txt")];
        files(&two).expect("files");
        opened().expect("open");
        // SAFETY: the block is asked about through the shell's own reader.
        let (count, second) = unsafe {
            let drop = GetClipboardData(u32::from(CF_HDROP));
            let mut name = [0u16; 64];
            let n = DragQueryFileW(drop, 1, name.as_mut_ptr(), 64) as usize;
            let said = String::from_utf16_lossy(&name[..n]);
            let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
            CloseClipboard();
            (count, said)
        };
        assert_eq!((count, second.as_str()), (2, r"C:\ş ğ.txt"));
    }
}
