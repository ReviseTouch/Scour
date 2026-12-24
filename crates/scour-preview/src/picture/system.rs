//! Native OS image decoders (Windows Imaging Component and macOS ImageIO) tried
//! before pure-Rust codecs; returns `None` when the OS lacks a codec.

use std::path::Path;

use crate::doc::PageImage;

/// Ask the operating system's native image framework to decode `path` to at
/// most `side` pixels on its longer edge, oriented and in straight RGBA8.
pub(super) fn decode(path: &Path, side: u32) -> Option<PageImage> {
    #[cfg(windows)]
    {
        win::decode(path, side)
    }
    #[cfg(target_os = "macos")]
    {
        macos::decode(path, side)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (path, side);
        None
    }
}

#[cfg(windows)]
mod win {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, SyncSender};
    use std::sync::{Mutex, OnceLock};

    use crate::doc::PageImage;
    use crate::picture::MOST_SIDE;

    struct Job {
        path: PathBuf,
        side: u32,
        reply: SyncSender<Option<PageImage>>,
    }

    pub fn decode(path: &Path, side: u32) -> Option<PageImage> {
        static TX: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
        let lock = TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let _ = std::thread::Builder::new()
                .name("scour-wic".into())
                .spawn(move || {
                    // SAFETY: dedicated worker thread initialized as WinRT MTA.
                    unsafe {
                        let _ = windows::Win32::System::WinRT::RoInitialize(
                            windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
                        );
                    }
                    while let Ok(job) = rx.recv() {
                        let _ = job.reply.send(decode_mta(&job.path, job.side));
                    }
                });
            Mutex::new(tx)
        });
        let (tx, rx) = mpsc::sync_channel(1);
        lock.lock()
            .ok()?
            .send(Job {
                path: path.to_path_buf(),
                side,
                reply: tx,
            })
            .ok()?;
        rx.recv().ok().flatten()
    }

    fn clean_path(path: &Path) -> String {
        let s = path.to_string_lossy().replace('/', r"\");
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else if let Some(plain) = s.strip_prefix(r"\\?\") {
            plain.to_owned()
        } else {
            s
        }
    }

    fn decode_mta(path: &Path, side: u32) -> Option<PageImage> {
        use windows::Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
            BitmapTransform, ColorManagementMode, ExifOrientationMode,
        };
        use windows::Storage::FileAccessMode;
        use windows::Storage::Streams::FileRandomAccessStream;
        use windows::core::HSTRING;

        let hpath = HSTRING::from(clean_path(path).as_str());
        let stream = FileRandomAccessStream::OpenAsync(&hpath, FileAccessMode::Read)
            .ok()?
            .join()
            .ok()?;
        let res = (|| {
            let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
            let pw = decoder.PixelWidth().ok()?;
            let ph = decoder.PixelHeight().ok()?;
            let ow = decoder.OrientedPixelWidth().unwrap_or(pw);
            let oh = decoder.OrientedPixelHeight().unwrap_or(ph);
            if pw == 0 || ph == 0 || pw > MOST_SIDE || ph > MOST_SIDE {
                return None;
            }
            let long = pw.max(ph);
            let (sw, sh) = if long > side {
                let sw = ((u64::from(pw) * u64::from(side) + u64::from(long) / 2)
                    / u64::from(long))
                .max(1) as u32;
                let sh = ((u64::from(ph) * u64::from(side) + u64::from(long) / 2)
                    / u64::from(long))
                .max(1) as u32;
                (sw, sh)
            } else {
                (pw, ph)
            };
            let transform = BitmapTransform::new().ok()?;
            if (sw, sh) != (pw, ph) {
                transform.SetScaledWidth(sw).ok()?;
                transform.SetScaledHeight(sh).ok()?;
                transform
                    .SetInterpolationMode(BitmapInterpolationMode::Fant)
                    .ok()?;
            }
            let data = decoder
                .GetPixelDataTransformedAsync(
                    BitmapPixelFormat::Rgba8,
                    BitmapAlphaMode::Straight,
                    &transform,
                    ExifOrientationMode::RespectExifOrientation,
                    ColorManagementMode::ColorManageToSRgb,
                )
                .ok()
                .and_then(|op| op.join().ok())
                .or_else(|| {
                    decoder
                        .GetPixelDataTransformedAsync(
                            BitmapPixelFormat::Rgba8,
                            BitmapAlphaMode::Straight,
                            &transform,
                            ExifOrientationMode::RespectExifOrientation,
                            ColorManagementMode::DoNotColorManage,
                        )
                        .ok()?
                        .join()
                        .ok()
                })?;
            let rgba: Vec<u8> = data.DetachPixelData().ok()?.to_vec();
            let swapped = pw != ph && ow == ph && oh == pw;
            let (width, height) = if swapped { (sh, sw) } else { (sw, sh) };
            let expected = (width as usize)
                .checked_mul(height as usize)?
                .checked_mul(4)?;
            (rgba.len() == expected).then_some(PageImage {
                width,
                height,
                rgba,
            })
        })();
        let _ = stream.Close();
        res
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::doc::PageImage;
    use crate::picture::MOST_SIDE;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            buf_len: isize,
            is_directory: u8,
        ) -> *const c_void;
        fn CFNumberCreate(
            allocator: *const c_void,
            the_type: isize,
            value_ptr: *const c_void,
        ) -> *const c_void;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        static kCGImageSourceCreateThumbnailFromImageAlways: *const c_void;
        static kCGImageSourceCreateThumbnailWithTransform: *const c_void;
        static kCGImageSourceThumbnailMaxPixelSize: *const c_void;
        fn CGImageSourceCreateWithURL(
            url: *const c_void,
            options: *const c_void,
        ) -> *const c_void;
        fn CGImageSourceCreateThumbnailAtIndex(
            isrc: *const c_void,
            index: usize,
            options: *const c_void,
        ) -> *const c_void;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageGetWidth(image: *const c_void) -> usize;
        fn CGImageGetHeight(image: *const c_void) -> usize;
        fn CGImageRelease(image: *const c_void);
        fn CGColorSpaceCreateDeviceRGB() -> *const c_void;
        fn CGColorSpaceRelease(space: *const c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *const c_void,
            bitmap_info: u32,
        ) -> *const c_void;
        fn CGContextDrawImage(ctx: *const c_void, rect: CGRect, image: *const c_void);
        fn CGContextRelease(ctx: *const c_void);
    }

    // kCFNumberSInt32Type = 3; kCGImageAlphaPremultipliedLast (1) | ByteOrder32Big (4 << 12).
    const CF_SINT32: isize = 3;
    const RGBA_PREMUL: u32 = 1 | (4 << 12);

    pub fn decode(path: &Path, side: u32) -> Option<PageImage> {
        let bytes = path.as_os_str().as_bytes();
        if bytes.is_empty() {
            return None;
        }
        let max_px = side.clamp(16, 4096) as i32;
        // SAFETY: every CoreFoundation / ImageIO / CoreGraphics handle is null-checked and released.
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                0,
            );
            if url.is_null() {
                return None;
            }
            let src = CGImageSourceCreateWithURL(url, std::ptr::null());
            CFRelease(url);
            if src.is_null() {
                return None;
            }
            let num = CFNumberCreate(
                std::ptr::null(),
                CF_SINT32,
                (&raw const max_px).cast(),
            );
            if num.is_null() {
                CFRelease(src);
                return None;
            }
            let keys = [
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ];
            let vals = [kCFBooleanTrue, kCFBooleanTrue, num];
            let opts = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                3,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            );
            CFRelease(num);
            if opts.is_null() {
                CFRelease(src);
                return None;
            }
            let image = CGImageSourceCreateThumbnailAtIndex(src, 0, opts);
            CFRelease(opts);
            CFRelease(src);
            if image.is_null() {
                return None;
            }
            let w = CGImageGetWidth(image);
            let h = CGImageGetHeight(image);
            let out = if w == 0 || h == 0 || w > MOST_SIDE as usize || h > MOST_SIDE as usize {
                None
            } else {
                let space = CGColorSpaceCreateDeviceRGB();
                if space.is_null() {
                    None
                } else {
                    let mut rgba = vec![0u8; w * h * 4];
                    let ctx = CGBitmapContextCreate(
                        rgba.as_mut_ptr().cast(),
                        w,
                        h,
                        8,
                        w * 4,
                        space,
                        RGBA_PREMUL,
                    );
                    CGColorSpaceRelease(space);
                    if ctx.is_null() {
                        None
                    } else {
                        let rect = CGRect {
                            origin: CGPoint { x: 0.0, y: 0.0 },
                            size: CGSize {
                                width: w as f64,
                                height: h as f64,
                            },
                        };
                        CGContextDrawImage(ctx, rect, image);
                        CGContextRelease(ctx);
                        unpremultiply(&mut rgba);
                        Some(PageImage {
                            width: w as u32,
                            height: h as u32,
                            rgba,
                        })
                    }
                }
            };
            CGImageRelease(image);
            out
        }
    }

    fn unpremultiply(px: &mut [u8]) {
        for p in px.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
}
