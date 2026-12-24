//! A photo at the screen's sharpness and a stretch of it at any zoom, a
//! film's frame, what EXIF and a film's container say, a PDF's words and
//! their boxes, and a player whose frames come back as pictures.
//!
//! Photos go through `BitmapRegionDecoder` and `BitmapFactory`, which skip
//! pixels by a power of two instead of reading what the screen cannot show;
//! the turn EXIF asks for is made in Rust, the same for a whole photo and a
//! stretch. `ThumbnailUtils` was the first way and is why photos came out
//! soft: for a JPEG it hands back the 160-pixel picture EXIF carries.

use super::{activity, on_context, pdf_renderer, pixels, text};
use crate::{PageFind, Picture, Played, Stored, Taken};
use jni::errors::Result;
use jni::objects::{JByteBuffer, JObject, JObjectArray, JString};
use jni::refs::Global;
use jni::signature::MethodSignature;
use jni::strings::JNIStr;
use jni::{Env, JValue, jni_sig, jni_str};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A call's value, or none with Java's exception cleared, so the calls after
/// it can still be made.
fn cleared<T>(env: &mut Env, r: Result<T>) -> Option<T> {
    if env.exception_check() {
        env.exception_clear();
    }
    r.ok()
}

fn path_string<'l>(env: &mut Env<'l>, path: &Path) -> Result<JString<'l>> {
    env.new_string(path.to_string_lossy().as_ref())
}

fn options<'l>(env: &mut Env<'l>) -> Result<JObject<'l>> {
    env.new_object(
        jni_str!("android/graphics/BitmapFactory$Options"),
        jni_sig!("()V"),
        &[],
    )
}

/// A photo's stored size and the turn its EXIF asks for, without reading
/// its pixels.
pub fn stored(path: &Path) -> Option<Stored> {
    on_context(|env, _| {
        let name = path_string(env, path)?;
        let opts = options(env)?;
        env.set_field(
            &opts,
            jni_str!("inJustDecodeBounds"),
            jni_sig!("Z"),
            JValue::Bool(true),
        )?;
        env.call_static_method(
            jni_str!("android/graphics/BitmapFactory"),
            jni_str!("decodeFile"),
            jni_sig!("(Ljava/lang/String;Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;"),
            &[JValue::Object(&name), JValue::Object(&opts)],
        )?;
        let w = env
            .get_field(&opts, jni_str!("outWidth"), jni_sig!("I"))?
            .i()?;
        let h = env
            .get_field(&opts, jni_str!("outHeight"), jni_sig!("I"))?
            .i()?;
        if w <= 0 || h <= 0 {
            return Ok(None);
        }
        let turn = orientation(env, &name);
        let orientation = cleared(env, turn).unwrap_or(1);
        Ok(Some(Stored {
            width: w as u32,
            height: h as u32,
            orientation,
        }))
    })
    .ok()
    .flatten()
}

fn exif<'l>(env: &mut Env<'l>, name: &JString) -> Result<JObject<'l>> {
    env.new_object(
        jni_str!("android/media/ExifInterface"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(name)],
    )
}

fn orientation(env: &mut Env, name: &JString) -> Result<u8> {
    let e = exif(env, name)?;
    let tag = env.new_string("Orientation")?;
    let o = env
        .call_method(
            &e,
            jni_str!("getAttributeInt"),
            jni_sig!("(Ljava/lang/String;I)I"),
            &[JValue::Object(&tag), JValue::Int(1)],
        )?
        .i()?;
    Ok(u8::try_from(o)
        .ok()
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1))
}

/// A stretch of a photo as it is stored — left, top, width, height — every
/// `sample`th pixel of it. Not turned: [`Picture::oriented`] does that.
pub fn picture_part(path: &Path, rect: [u32; 4], sample: u32) -> Option<Picture> {
    on_context(|env, _| {
        let name = path_string(env, path)?;
        let opts = options(env)?;
        let sample = i32::try_from(sample.max(1)).unwrap_or(1);
        env.set_field(
            &opts,
            jni_str!("inSampleSize"),
            jni_sig!("I"),
            JValue::Int(sample),
        )?;
        let [l, t, w, h] = rect.map(|v| i32::try_from(v).unwrap_or(i32::MAX));
        let made = env
            .call_static_method(
                jni_str!("android/graphics/BitmapRegionDecoder"),
                jni_str!("newInstance"),
                jni_sig!("(Ljava/lang/String;)Landroid/graphics/BitmapRegionDecoder;"),
                &[JValue::Object(&name)],
            )
            .and_then(|v| v.l());
        if let Some(decoder) = cleared(env, made).filter(|d| !d.is_null()) {
            let r = env.new_object(
                jni_str!("android/graphics/Rect"),
                jni_sig!("(IIII)V"),
                &[
                    JValue::Int(l),
                    JValue::Int(t),
                    JValue::Int(l.saturating_add(w)),
                    JValue::Int(t.saturating_add(h)),
                ],
            )?;
            let bitmap = env
                .call_method(
                    &decoder,
                    jni_str!("decodeRegion"),
                    jni_sig!("(Landroid/graphics/Rect;Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;"),
                    &[JValue::Object(&r), JValue::Object(&opts)],
                )
                .and_then(|v| v.l());
            let bitmap = cleared(env, bitmap);
            env.call_method(&decoder, jni_str!("recycle"), jni_sig!("()V"), &[])?;
            if let Some(b) = bitmap.filter(|b| !b.is_null()) {
                return pixels(env, &b);
            }
        }
        // What the region decoder does not read — a GIF, an AVIF — whole,
        // then cut.
        let bitmap = env
            .call_static_method(
                jni_str!("android/graphics/BitmapFactory"),
                jni_str!("decodeFile"),
                jni_sig!("(Ljava/lang/String;Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;"),
                &[JValue::Object(&name), JValue::Object(&opts)],
            )?
            .l()?;
        let s = sample as u32;
        Ok(pixels(env, &bitmap)?.map(|p| p.cut(rect.map(|v| v / s))))
    })
    .ok()
    .flatten()
}

fn retriever<'l>(env: &mut Env<'l>, path: &Path) -> Result<JObject<'l>> {
    let mmr = env.new_object(
        jni_str!("android/media/MediaMetadataRetriever"),
        jni_sig!("()V"),
        &[],
    )?;
    let name = path_string(env, path)?;
    env.call_method(
        &mmr,
        jni_str!("setDataSource"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(&name)],
    )?;
    Ok(mmr)
}

fn release(env: &mut Env, mmr: &JObject) {
    let r = env.call_method(mmr, jni_str!("release"), jni_sig!("()V"), &[]);
    cleared(env, r);
}

fn meta(env: &mut Env, mmr: &JObject, key: i32) -> String {
    let got = env
        .call_method(
            mmr,
            jni_str!("extractMetadata"),
            jni_sig!("(I)Ljava/lang/String;"),
            &[JValue::Int(key)],
        )
        .and_then(|v| v.l());
    match cleared(env, got) {
        Some(s) if !s.is_null() => text(env, &s).unwrap_or_default(),
        _ => String::new(),
    }
}

/// A film's frame `millis` in, at most `edge` pixels on its longer side,
/// upright: the system's reader turns it.
pub fn frame_at(path: &Path, millis: u64, edge: u32) -> Option<Picture> {
    on_context(|env, _| {
        let mmr = retriever(env, path)?;
        let edge = i32::try_from(edge).unwrap_or(1280);
        // `OPTION_CLOSEST_SYNC`.
        let got = env
            .call_method(
                &mmr,
                jni_str!("getScaledFrameAtTime"),
                jni_sig!("(JIII)Landroid/graphics/Bitmap;"),
                &[
                    JValue::Long(i64::try_from(millis * 1000).unwrap_or(0)),
                    JValue::Int(2),
                    JValue::Int(edge),
                    JValue::Int(edge),
                ],
            )
            .and_then(|v| v.l());
        let bitmap = cleared(env, got);
        release(env, &mmr);
        match bitmap {
            Some(b) if !b.is_null() => pixels(env, &b),
            _ => Ok(None),
        }
    })
    .ok()
    .flatten()
}

/// What a film's container says through the system's reader.
pub fn played(path: &Path) -> Option<Played> {
    on_context(|env, _| {
        let mmr = retriever(env, path)?;
        let num = |s: String| s.trim().parse::<u64>().unwrap_or(0);
        // `METADATA_KEY_*`.
        let millis = num(meta(env, &mmr, 9));
        let width = num(meta(env, &mmr, 18)) as u32;
        let height = num(meta(env, &mmr, 19)) as u32;
        let turn = num(meta(env, &mmr, 24)) as u32;
        let bits = num(meta(env, &mmr, 20));
        let when = meta(env, &mmr, 5);
        let place = crate::pixels::iso6709(&meta(env, &mmr, 23));
        let frames = num(meta(env, &mmr, 32));
        release(env, &mmr);
        Ok(Some(Played {
            millis,
            width,
            height,
            turn,
            frames_per_second: if millis > 0 {
                frames as f32 * 1000.0 / millis as f32
            } else {
                0.0
            },
            bits_per_second: bits,
            when: if when.starts_with("1904") || when.starts_with("1970") {
                String::new()
            } else {
                when
            },
            place,
        }))
    })
    .ok()
    .flatten()
}

/// What a photo's EXIF says of how it was taken.
pub fn taken(path: &Path) -> Option<Taken> {
    on_context(|env, _| {
        let name = path_string(env, path)?;
        let e = exif(env, &name)?;
        let get = |env: &mut Env, tag: &str| -> String {
            let Ok(t) = env.new_string(tag) else {
                return String::new();
            };
            let got = env
                .call_method(
                    &e,
                    jni_str!("getAttribute"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(&t)],
                )
                .and_then(|v| v.l());
            match cleared(env, got) {
                Some(s) if !s.is_null() => text(env, &s).unwrap_or_default().trim().to_owned(),
                _ => String::new(),
            }
        };
        let mut when = get(env, "DateTimeOriginal");
        if when.is_empty() {
            when = get(env, "DateTime");
        }
        let make = get(env, "Make");
        let model = get(env, "Model");
        let f = get(env, "FNumber");
        let t = get(env, "ExposureTime");
        // EXIF 2.3's name, then 2.2's, which an older file is read under.
        let mut iso = get(env, "PhotographicSensitivity");
        if iso.is_empty() {
            iso = get(env, "ISOSpeedRatings");
        }
        let focal = get(env, "FocalLength");
        let place = {
            let out = env.new_float_array(2)?;
            let got = env
                .call_method(
                    &e,
                    jni_str!("getLatLong"),
                    jni_sig!("([F)Z"),
                    &[JValue::Object(&out)],
                )
                .and_then(|v| v.z());
            if cleared(env, got) == Some(true) {
                let mut ll = [0f32; 2];
                out.get_region(env, 0, &mut ll)?;
                Some((f64::from(ll[0]), f64::from(ll[1])))
            } else {
                None
            }
        };
        Ok(Some(crate::pixels::taken_said(
            when, make, model, place, &f, &t, &iso, &focal,
        )))
    })
    .ok()
    .flatten()
}

/// Each page's size in points, the first `most` of them.
pub fn pdf_sizes(path: &Path, most: u32) -> Vec<(f32, f32)> {
    on_context(|env, _| {
        let Some(renderer) = pdf_renderer(env, path)? else {
            return Ok(Vec::new());
        };
        let n = env
            .call_method(&renderer, jni_str!("getPageCount"), jni_sig!("()I"), &[])?
            .i()?;
        let mut sizes = Vec::new();
        for i in 0..n.min(i32::try_from(most).unwrap_or(i32::MAX)) {
            let page = open_page(env, &renderer, i)?;
            let (w, h) = page_size(env, &page)?;
            env.call_method(&page, jni_str!("close"), jni_sig!("()V"), &[])?;
            sizes.push((w, h));
        }
        env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
        Ok(sizes)
    })
    .unwrap_or_default()
}

fn open_page<'l>(env: &mut Env<'l>, renderer: &JObject, i: i32) -> Result<JObject<'l>> {
    env.call_method(
        renderer,
        jni_str!("openPage"),
        jni_sig!("(I)Landroid/graphics/pdf/PdfRenderer$Page;"),
        &[JValue::Int(i)],
    )?
    .l()
}

fn page_size(env: &mut Env, page: &JObject) -> Result<(f32, f32)> {
    let w = env
        .call_method(page, jni_str!("getWidth"), jni_sig!("()I"), &[])?
        .i()?;
    let h = env
        .call_method(page, jni_str!("getHeight"), jni_sig!("()I"), &[])?
        .i()?;
    Ok((w.max(1) as f32, h.max(1) as f32))
}

/// A stretch of a page — shares of it, left, top, right, bottom — drawn
/// `width` pixels wide on white.
pub fn pdf_part(path: &Path, page: u32, part: [f32; 4], width: u32) -> Option<Picture> {
    on_context(|env, _| {
        let Some(renderer) = pdf_renderer(env, path)? else {
            return Ok(None);
        };
        let n = env
            .call_method(&renderer, jni_str!("getPageCount"), jni_sig!("()I"), &[])?
            .i()?;
        let at = i32::try_from(page).unwrap_or(i32::MAX);
        if at >= n {
            env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
            return Ok(None);
        }
        let sheet = open_page(env, &renderer, at)?;
        let (pw, ph) = page_size(env, &sheet)?;
        let [l, t, r, b] = part.map(|v| v.clamp(0.0, 1.0));
        let span = ((r - l) * pw).max(1.0);
        let scale = width.max(1) as f32 / span;
        let height = (((b - t) * ph * scale).round() as i32).clamp(1, 8000);
        let config = env
            .get_static_field(
                jni_str!("android/graphics/Bitmap$Config"),
                jni_str!("ARGB_8888"),
                jni_sig!("Landroid/graphics/Bitmap$Config;"),
            )?
            .l()?;
        let bitmap = env
            .call_static_method(
                jni_str!("android/graphics/Bitmap"),
                jni_str!("createBitmap"),
                jni_sig!("(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;"),
                &[
                    JValue::Int(i32::try_from(width).unwrap_or(1080)),
                    JValue::Int(height),
                    JValue::Object(&config),
                ],
            )?
            .l()?;
        env.call_method(
            &bitmap,
            jni_str!("eraseColor"),
            jni_sig!("(I)V"),
            &[JValue::Int(-1)],
        )?;
        let matrix = env.new_object(jni_str!("android/graphics/Matrix"), jni_sig!("()V"), &[])?;
        env.call_method(
            &matrix,
            jni_str!("postScale"),
            jni_sig!("(FF)Z"),
            &[JValue::Float(scale), JValue::Float(scale)],
        )?;
        env.call_method(
            &matrix,
            jni_str!("postTranslate"),
            jni_sig!("(FF)Z"),
            &[
                JValue::Float(-l * pw * scale),
                JValue::Float(-t * ph * scale),
            ],
        )?;
        let none = JObject::null();
        env.call_method(
            &sheet,
            jni_str!("render"),
            jni_sig!(
                "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Matrix;I)V"
            ),
            &[
                JValue::Object(&bitmap),
                JValue::Object(&none),
                JValue::Object(&matrix),
                JValue::Int(1),
            ],
        )?;
        env.call_method(&sheet, jni_str!("close"), jni_sig!("()V"), &[])?;
        env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
        pixels(env, &bitmap)
    })
    .ok()
    .flatten()
}

/// Every place on the first `most` pages where one of `words` is, in page
/// order and down each page, through the renderer's own search (Android
/// 15): what the page draws is what is searched.
pub fn pdf_finds(path: &Path, words: &[String], most: u32) -> Vec<PageFind> {
    if words.is_empty() {
        return Vec::new();
    }
    on_context(|env, _| {
        let Some(renderer) = pdf_renderer(env, path)? else {
            return Ok(Vec::new());
        };
        let n = env
            .call_method(&renderer, jni_str!("getPageCount"), jni_sig!("()I"), &[])?
            .i()?;
        let mut found = Vec::new();
        for i in 0..n.min(i32::try_from(most).unwrap_or(i32::MAX)) {
            let page = open_page(env, &renderer, i)?;
            let (pw, ph) = page_size(env, &page)?;
            let mut on_page: Vec<Vec<[f32; 4]>> = Vec::new();
            for word in words {
                let w = env.new_string(word)?;
                let got = env
                    .call_method(
                        &page,
                        jni_str!("searchText"),
                        jni_sig!("(Ljava/lang/String;)Ljava/util/List;"),
                        &[JValue::Object(&w)],
                    )
                    .and_then(|v| v.l());
                let Some(list) = cleared(env, got).filter(|l| !l.is_null()) else {
                    continue;
                };
                for m in items(env, &list)? {
                    let rects = env
                        .call_method(
                            &m,
                            jni_str!("getBounds"),
                            jni_sig!("()Ljava/util/List;"),
                            &[],
                        )?
                        .l()?;
                    let mut boxes = Vec::new();
                    for r in items(env, &rects)? {
                        let side = |env: &mut Env, name| -> Result<f32> {
                            env.get_field(&r, name, jni_sig!("F"))?.f()
                        };
                        boxes.push([
                            side(env, jni_str!("left"))? / pw,
                            side(env, jni_str!("top"))? / ph,
                            side(env, jni_str!("right"))? / pw,
                            side(env, jni_str!("bottom"))? / ph,
                        ]);
                    }
                    if !boxes.is_empty() {
                        on_page.push(boxes);
                    }
                }
            }
            env.call_method(&page, jni_str!("close"), jni_sig!("()V"), &[])?;
            on_page.sort_by(|a, b| {
                (a[0][1], a[0][0])
                    .partial_cmp(&(b[0][1], b[0][0]))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            found.extend(on_page.into_iter().map(|boxes| PageFind {
                page: i as u32,
                boxes,
            }));
        }
        env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
        Ok(found)
    })
    .unwrap_or_default()
}

/// A `java.util.List`'s items.
fn items<'l>(env: &mut Env<'l>, list: &JObject) -> Result<Vec<JObject<'l>>> {
    let n = env
        .call_method(list, jni_str!("size"), jni_sig!("()I"), &[])?
        .i()?;
    (0..n)
        .map(|i| {
            env.call_method(
                list,
                jni_str!("get"),
                jni_sig!("(I)Ljava/lang/Object;"),
                &[JValue::Int(i)],
            )?
            .l()
        })
        .collect()
}

/// The activity on its side for a film on the whole screen; off, turned as
/// the `turn=` setting says (`Scour.java`).
pub fn set_landscape(on: bool) {
    // The glue's context is the application, which has no orientation.
    let Some(activity) = activity() else {
        return;
    };
    let r = on_context(|env, _| {
        // SAFETY: the glue's global reference to the activity, alive while
        // it is; a `JObject` does not delete it.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        env.call_method(
            &activity,
            jni_str!("film"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(on)],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("scour: the screen was not turned: {e}");
    }
}

/// When the window turns sideways: `screen`, on a large screen only;
/// `never`; `always`. The activity reads it from the settings at its start;
/// this is for a change.
pub fn set_turning(how: &str) {
    let Some(activity) = activity() else {
        return;
    };
    let r = on_context(|env, _| {
        // SAFETY: as in `set_landscape`.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let how = env.new_string(how)?;
        env.call_method(
            &activity,
            jni_str!("turning"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&how)],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("scour: the turning was not set: {e}");
    }
}

/// Whether the app is the one in front: a film stops when it is not.
pub fn in_front() -> bool {
    on_context(|env, _| {
        let info = env.new_object(
            jni_str!("android/app/ActivityManager$RunningAppProcessInfo"),
            jni_sig!("()V"),
            &[],
        )?;
        env.call_static_method(
            jni_str!("android/app/ActivityManager"),
            jni_str!("getMyMemoryState"),
            jni_sig!("(Landroid/app/ActivityManager$RunningAppProcessInfo;)V"),
            &[JValue::Object(&info)],
        )?;
        let importance = env
            .get_field(&info, jni_str!("importance"), jni_sig!("I"))?
            .i()?;
        // `IMPORTANCE_FOREGROUND`.
        Ok(importance <= 100)
    })
    .unwrap_or(true)
}

/// What the window and a film's own thread share: stop, and a place asked
/// for (`NONE` when none is).
#[derive(Debug)]
struct Shared {
    stop: AtomicBool,
    seek: AtomicU64,
}

const NONE: u64 = u64::MAX;

/// A film without sound keeps its own time: the player of its sound would
/// have none to keep.
#[derive(Debug, Default)]
struct Own {
    at: u64,
    since: Option<Instant>,
    length: u64,
}

impl Own {
    fn now(&self) -> u64 {
        let t = self.at + self.since.map_or(0, |s| s.elapsed().as_millis() as u64);
        if self.length > 0 {
            t.min(self.length)
        } else {
            t
        }
    }
}

/// A film or a sound. The system's `MediaPlayer` plays the sound and keeps
/// the time; a film's pictures are decoded on a thread of their own by a
/// `MediaCodec` with no surface, read through `getOutputImage`, and handed
/// to `frames` when the time reaches them, so the window draws them and
/// its own controls over them.
///
/// Why not the player's own pictures through an `ImageReader`: on a
/// MediaTek phone (`c2.mtk.avc.decoder`) the reader is handed the decoder's
/// own compressed layout (format `0x7F000010`) described as plain NV12, and
/// every frame reads as green noise. A codec with no surface must give
/// plain YUV — what the platform's own tests check.
#[derive(Debug)]
pub struct Player {
    media: Global<JObject<'static>>,
    edge: Arc<AtomicU32>,
    seen: Arc<AtomicU64>,
    own: Option<Arc<Mutex<Own>>>,
    film: Option<(Arc<Shared>, JoinHandle<()>)>,
}

impl Player {
    /// Opens `path`, ready to play from its start. A film with `frames`
    /// sends each frame there, at most `edge` pixels on its longer side.
    pub fn open(path: &Path, frames: Option<crate::Frames>, edge: u32) -> io::Result<Player> {
        let edge = Arc::new(AtomicU32::new(edge));
        let seen = Arc::new(AtomicU64::new(0));
        let (media, clock) = on_context(|env, _| {
            let mp = env.new_object(jni_str!("android/media/MediaPlayer"), jni_sig!("()V"), &[])?;
            let name = path_string(env, path)?;
            env.call_method(
                &mp,
                jni_str!("setDataSource"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&name)],
            )?;
            env.call_method(&mp, jni_str!("prepare"), jni_sig!("()V"), &[])?;
            Ok((env.new_global_ref(&mp)?, env.new_global_ref(&mp)?))
        })?;
        let mut own = None;
        let mut film = None;
        if let Some(frames) = frames
            && let Some(f) = played(path).filter(|f| f.width > 0 && f.height > 0)
        {
            if !has_sound(path) {
                own = Some(Arc::new(Mutex::new(Own {
                    length: f.millis,
                    ..Own::default()
                })));
            }
            let shared = Arc::new(Shared {
                stop: AtomicBool::new(false),
                seek: AtomicU64::new(NONE),
            });
            let time = match &own {
                Some(o) => Time::Own(Arc::clone(o)),
                None => Time::Sound(clock),
            };
            let (sh, e, s, turn) = (
                Arc::clone(&shared),
                Arc::clone(&edge),
                Arc::clone(&seen),
                f.turn,
            );
            let path = path.to_path_buf();
            let thread = std::thread::Builder::new()
                .name("scour-film".into())
                .spawn(move || {
                    let r =
                        on_context(|env, _| decode(env, &path, &time, &sh, &e, &s, turn, frames));
                    if let Err(err) = r {
                        eprintln!("scour: a film's pictures stopped: {err}");
                    }
                })?;
            film = Some((shared, thread));
        }
        Ok(Player {
            media,
            edge,
            seen,
            own,
            film,
        })
    }

    fn call(&self, name: &JNIStr, sig: &MethodSignature, args: &[JValue]) {
        let _ = on_context(|env, _| {
            env.call_method(self.media.as_obj(), name, sig, args)?;
            Ok(())
        });
    }

    pub fn play(&self) {
        if let Some(own) = &self.own {
            let mut o = own.lock().unwrap_or_else(|e| e.into_inner());
            if o.length > 0 && o.now() >= o.length {
                o.at = 0;
                self.asked(0);
            }
            if o.since.is_none() {
                o.since = Some(Instant::now());
            }
            return;
        }
        self.call(jni_str!("start"), &jni_sig!("()V"), &[]);
    }

    pub fn pause(&self) {
        if let Some(own) = &self.own {
            let mut o = own.lock().unwrap_or_else(|e| e.into_inner());
            o.at = o.now();
            o.since = None;
            return;
        }
        self.call(jni_str!("pause"), &jni_sig!("()V"), &[]);
    }

    /// The film's thread told to go to `millis`.
    fn asked(&self, millis: u64) {
        if let Some((shared, _)) = &self.film {
            shared.seek.store(millis, Ordering::Relaxed);
        }
    }

    /// To `millis`, the frame there and not the key frame before it.
    pub fn seek(&self, millis: u64) {
        self.asked(millis);
        if let Some(own) = &self.own {
            let mut o = own.lock().unwrap_or_else(|e| e.into_inner());
            o.at = if o.length > 0 {
                millis.min(o.length)
            } else {
                millis
            };
            if o.since.is_some() {
                o.since = Some(Instant::now());
            }
            return;
        }
        // `SEEK_CLOSEST`.
        self.call(
            jni_str!("seekTo"),
            &jni_sig!("(JI)V"),
            &[
                JValue::Long(i64::try_from(millis).unwrap_or(0)),
                JValue::Int(3),
            ],
        );
    }

    pub fn mute(&self, on: bool) {
        let v = if on { 0.0 } else { 1.0 };
        self.call(
            jni_str!("setVolume"),
            &jni_sig!("(FF)V"),
            &[JValue::Float(v), JValue::Float(v)],
        );
    }

    fn int(&self, name: &JNIStr) -> i32 {
        on_context(|env, _| {
            env.call_method(self.media.as_obj(), name, jni_sig!("()I"), &[])?
                .i()
        })
        .unwrap_or(0)
    }

    pub fn position(&self) -> u64 {
        if let Some(own) = &self.own {
            return own.lock().unwrap_or_else(|e| e.into_inner()).now();
        }
        u64::try_from(self.int(jni_str!("getCurrentPosition"))).unwrap_or(0)
    }

    pub fn length(&self) -> u64 {
        if let Some(own) = &self.own {
            return own.lock().unwrap_or_else(|e| e.into_inner()).length;
        }
        u64::try_from(self.int(jni_str!("getDuration"))).unwrap_or(0)
    }

    pub fn playing(&self) -> bool {
        if let Some(own) = &self.own {
            let o = own.lock().unwrap_or_else(|e| e.into_inner());
            return o.since.is_some() && (o.length == 0 || o.now() < o.length);
        }
        on_context(|env, _| {
            env.call_method(
                self.media.as_obj(),
                jni_str!("isPlaying"),
                jni_sig!("()Z"),
                &[],
            )?
            .z()
        })
        .unwrap_or(false)
    }

    /// Frames at most `edge` pixels on their longer side from now on.
    pub fn set_edge(&self, edge: u32) {
        self.edge.store(edge, Ordering::Relaxed);
    }

    /// How many frames have come: none while playing means the decoder
    /// cannot hand its frames to the app.
    pub fn frames(&self) -> u64 {
        self.seen.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some((shared, thread)) = self.film.take() {
            shared.stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
        self.call(jni_str!("release"), &jni_sig!("()V"), &[]);
    }
}

/// Whether a file has a sound track, by the system's reader.
fn has_sound(path: &Path) -> bool {
    on_context(|env, _| {
        let r = env.new_object(
            jni_str!("android/media/MediaMetadataRetriever"),
            jni_sig!("()V"),
            &[],
        )?;
        let name = path_string(env, path)?;
        let set = env.call_method(
            &r,
            jni_str!("setDataSource"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&name)],
        );
        // `METADATA_KEY_HAS_AUDIO`.
        let said = match cleared(env, set) {
            Some(_) => {
                let v = env
                    .call_method(
                        &r,
                        jni_str!("extractMetadata"),
                        jni_sig!("(I)Ljava/lang/String;"),
                        &[JValue::Int(16)],
                    )
                    .and_then(|v| v.l());
                match cleared(env, v) {
                    Some(v) if !v.is_null() => text(env, &v).unwrap_or_default(),
                    _ => String::new(),
                }
            }
            None => String::new(),
        };
        let _ = env.call_method(&r, jni_str!("release"), jni_sig!("()V"), &[]);
        Ok(said == "yes")
    })
    .unwrap_or(true)
}

/// Where a film's time comes from.
enum Time {
    Sound(Global<JObject<'static>>),
    Own(Arc<Mutex<Own>>),
}

impl Time {
    fn now(&self, env: &mut Env) -> u64 {
        match self {
            Time::Own(o) => o.lock().unwrap_or_else(|e| e.into_inner()).now(),
            Time::Sound(mp) => {
                let at = env
                    .call_method(
                        mp.as_obj(),
                        jni_str!("getCurrentPosition"),
                        jni_sig!("()I"),
                        &[],
                    )
                    .and_then(|v| v.i());
                cleared(env, at).map_or(0, |v| u64::try_from(v).unwrap_or(0))
            }
        }
    }
}

/// A film's pictures, decoded and handed over as its time reaches each,
/// until the player is dropped. Late ones are let go undrawn; after a seek
/// the ones before the place are decoded and let go.
#[allow(clippy::too_many_arguments)]
fn decode(
    env: &mut Env,
    path: &Path,
    time: &Time,
    shared: &Shared,
    edge: &AtomicU32,
    seen: &AtomicU64,
    turn: u32,
    mut frames: crate::Frames,
) -> Result<()> {
    let ex = env.new_object(
        jni_str!("android/media/MediaExtractor"),
        jni_sig!("()V"),
        &[],
    )?;
    let name = path_string(env, path)?;
    env.call_method(
        &ex,
        jni_str!("setDataSource"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(&name)],
    )?;
    let tracks = env
        .call_method(&ex, jni_str!("getTrackCount"), jni_sig!("()I"), &[])?
        .i()?;
    let mime_key = env.new_string("mime")?;
    let mut chosen = None;
    for i in 0..tracks {
        let format = env
            .call_method(
                &ex,
                jni_str!("getTrackFormat"),
                jni_sig!("(I)Landroid/media/MediaFormat;"),
                &[JValue::Int(i)],
            )?
            .l()?;
        let mime = env
            .call_method(
                &format,
                jni_str!("getString"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&mime_key)],
            )?
            .l()?;
        if !mime.is_null() && text(env, &mime)?.starts_with("video/") {
            chosen = Some((i, format, mime));
            break;
        }
    }
    let Some((track, format, mime)) = chosen else {
        return Ok(());
    };
    env.call_method(
        &ex,
        jni_str!("selectTrack"),
        jni_sig!("(I)V"),
        &[JValue::Int(track)],
    )?;
    let codec = env
        .call_static_method(
            jni_str!("android/media/MediaCodec"),
            jni_str!("createDecoderByType"),
            jni_sig!("(Ljava/lang/String;)Landroid/media/MediaCodec;"),
            &[JValue::Object(&mime)],
        )?
        .l()?;
    let none = JObject::null();
    env.call_method(
        &codec,
        jni_str!("configure"),
        jni_sig!(
            "(Landroid/media/MediaFormat;Landroid/view/Surface;Landroid/media/MediaCrypto;I)V"
        ),
        &[
            JValue::Object(&format),
            JValue::Object(&none),
            JValue::Object(&none),
            JValue::Int(0),
        ],
    )?;
    env.call_method(&codec, jni_str!("start"), jni_sig!("()V"), &[])?;
    let info = env.new_object(
        jni_str!("android/media/MediaCodec$BufferInfo"),
        jni_sig!("()V"),
        &[],
    )?;
    let r = frames_loop(
        env,
        &ex,
        &codec,
        &info,
        time,
        shared,
        edge,
        seen,
        turn,
        &mut frames,
    );
    if env.exception_check() {
        env.exception_clear();
    }
    let _ = env.call_method(&codec, jni_str!("stop"), jni_sig!("()V"), &[]);
    let _ = cleared(env, Ok(()));
    let _ = env.call_method(&codec, jni_str!("release"), jni_sig!("()V"), &[]);
    let _ = env.call_method(&ex, jni_str!("release"), jni_sig!("()V"), &[]);
    let _ = cleared(env, Ok(()));
    r
}

/// `BUFFER_FLAG_END_OF_STREAM`.
const END: i32 = 4;

#[allow(clippy::too_many_arguments)]
fn frames_loop(
    env: &mut Env,
    ex: &JObject,
    codec: &JObject,
    info: &JObject,
    time: &Time,
    shared: &Shared,
    edge: &AtomicU32,
    seen: &AtomicU64,
    turn: u32,
    frames: &mut crate::Frames,
) -> Result<()> {
    let mut fed_all = false;
    let mut ended = false;
    // Pictures before this are decoded and let go: a seek's place.
    let mut skip_to: i64 = 0;
    // The first picture after a start or a seek is drawn however late.
    let mut fresh = true;
    while !shared.stop.load(Ordering::Relaxed) {
        let asked = shared.seek.swap(NONE, Ordering::Relaxed);
        if asked != NONE {
            env.call_method(codec, jni_str!("flush"), jni_sig!("()V"), &[])?;
            let us = i64::try_from(asked.saturating_mul(1000)).unwrap_or(i64::MAX);
            // `SEEK_TO_PREVIOUS_SYNC`.
            env.call_method(
                ex,
                jni_str!("seekTo"),
                jni_sig!("(JI)V"),
                &[JValue::Long(us), JValue::Int(0)],
            )?;
            fed_all = false;
            ended = false;
            skip_to = us;
            fresh = true;
        }
        if ended {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        env.with_local_frame(16, |env| -> Result<()> {
            if !fed_all {
                let i = env
                    .call_method(
                        codec,
                        jni_str!("dequeueInputBuffer"),
                        jni_sig!("(J)I"),
                        &[JValue::Long(5000)],
                    )?
                    .i()?;
                if i >= 0 {
                    let buf = env
                        .call_method(
                            codec,
                            jni_str!("getInputBuffer"),
                            jni_sig!("(I)Ljava/nio/ByteBuffer;"),
                            &[JValue::Int(i)],
                        )?
                        .l()?;
                    let n = env
                        .call_method(
                            ex,
                            jni_str!("readSampleData"),
                            jni_sig!("(Ljava/nio/ByteBuffer;I)I"),
                            &[JValue::Object(&buf), JValue::Int(0)],
                        )?
                        .i()?;
                    if n < 0 {
                        env.call_method(
                            codec,
                            jni_str!("queueInputBuffer"),
                            jni_sig!("(IIIJI)V"),
                            &[
                                JValue::Int(i),
                                JValue::Int(0),
                                JValue::Int(0),
                                JValue::Long(0),
                                JValue::Int(END),
                            ],
                        )?;
                        fed_all = true;
                    } else {
                        let at = env
                            .call_method(ex, jni_str!("getSampleTime"), jni_sig!("()J"), &[])?
                            .j()?;
                        env.call_method(
                            codec,
                            jni_str!("queueInputBuffer"),
                            jni_sig!("(IIIJI)V"),
                            &[
                                JValue::Int(i),
                                JValue::Int(0),
                                JValue::Int(n),
                                JValue::Long(at),
                                JValue::Int(0),
                            ],
                        )?;
                        env.call_method(ex, jni_str!("advance"), jni_sig!("()Z"), &[])?;
                    }
                }
            }
            let o = env
                .call_method(
                    codec,
                    jni_str!("dequeueOutputBuffer"),
                    jni_sig!("(Landroid/media/MediaCodec$BufferInfo;J)I"),
                    &[JValue::Object(info), JValue::Long(10_000)],
                )?
                .i()?;
            if o < 0 {
                return Ok(());
            }
            let pts = env
                .get_field(info, jni_str!("presentationTimeUs"), jni_sig!("J"))?
                .j()?;
            let flags = env.get_field(info, jni_str!("flags"), jni_sig!("I"))?.i()?;
            if flags & END != 0 {
                ended = true;
            }
            let mut draw = pts >= skip_to;
            if draw {
                // Wait for the time to reach it; a seek or a stop breaks in.
                let mut last = u64::MAX;
                loop {
                    if shared.stop.load(Ordering::Relaxed)
                        || shared.seek.load(Ordering::Relaxed) != NONE
                    {
                        draw = false;
                        break;
                    }
                    let now = time.now(env);
                    let ahead = pts / 1000 - i64::try_from(now).unwrap_or(i64::MAX);
                    if ahead <= 8 {
                        // Over a frame and a half late: let it go, the next is near.
                        if ahead < -60 && !fresh {
                            draw = false;
                        }
                        break;
                    }
                    // A paused film's time stands still: look again less often.
                    let nap = if now == last {
                        40
                    } else {
                        ahead.clamp(1, 15) as u64
                    };
                    last = now;
                    std::thread::sleep(Duration::from_millis(nap));
                }
            }
            if draw {
                let image = env
                    .call_method(
                        codec,
                        jni_str!("getOutputImage"),
                        jni_sig!("(I)Landroid/media/Image;"),
                        &[JValue::Int(o)],
                    )?
                    .l()?;
                if !image.is_null() {
                    let picture = picture_of_image(env, &image, edge.load(Ordering::Relaxed), turn);
                    let _ = env.call_method(&image, jni_str!("close"), jni_sig!("()V"), &[]);
                    if let Some(p) = picture? {
                        seen.fetch_add(1, Ordering::Relaxed);
                        frames(p);
                        fresh = false;
                    }
                }
            }
            env.call_method(
                codec,
                jni_str!("releaseOutputBuffer"),
                jni_sig!("(IZ)V"),
                &[JValue::Int(o), JValue::Bool(false)],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

/// A decoder's `Image` as a picture: its three planes read where they lie.
fn picture_of_image(
    env: &mut Env,
    image: &JObject,
    edge: u32,
    turn: u32,
) -> Result<Option<Picture>> {
    let crop = env
        .call_method(
            image,
            jni_str!("getCropRect"),
            jni_sig!("()Landroid/graphics/Rect;"),
            &[],
        )?
        .l()?;
    let side = |env: &mut Env, name: &JNIStr| -> Result<i32> {
        env.get_field(&crop, name, jni_sig!("I"))?.i()
    };
    let (left, top) = (side(env, jni_str!("left"))?, side(env, jni_str!("top"))?);
    let (right, bottom) = (
        side(env, jni_str!("right"))?,
        side(env, jni_str!("bottom"))?,
    );
    let planes = env
        .call_method(
            image,
            jni_str!("getPlanes"),
            jni_sig!("()[Landroid/media/Image$Plane;"),
            &[],
        )?
        .l()?;
    let planes = env.cast_local::<JObjectArray>(planes)?;
    if planes.len(env)? < 3 {
        return Ok(None);
    }
    let mut data: Vec<&[u8]> = Vec::with_capacity(3);
    let mut rows = [0usize; 3];
    let mut steps = [0usize; 3];
    for i in 0..3 {
        let plane = planes.get_element(env, i)?;
        let buf = env
            .call_method(
                &plane,
                jni_str!("getBuffer"),
                jni_sig!("()Ljava/nio/ByteBuffer;"),
                &[],
            )?
            .l()?;
        rows[i] = env
            .call_method(&plane, jni_str!("getRowStride"), jni_sig!("()I"), &[])?
            .i()?
            .max(0) as usize;
        steps[i] = env
            .call_method(&plane, jni_str!("getPixelStride"), jni_sig!("()I"), &[])?
            .i()?
            .max(0) as usize;
        let buf = env.cast_local::<JByteBuffer>(buf)?;
        let at = env.get_direct_buffer_address(&buf)?;
        let len = env.get_direct_buffer_capacity(&buf)?;
        if at.is_null() {
            return Ok(None);
        }
        // SAFETY: the codec's buffer, alive until the image is closed, which
        // the caller does after the picture is made.
        data.push(unsafe { std::slice::from_raw_parts(at.cast_const(), len) });
    }
    let planes = crate::Planes {
        y: data[0],
        u: data[1],
        v: data[2],
        y_row: rows[0],
        uv_row: rows[1],
        uv_step: steps[1].max(1),
        left: left.max(0) as u32,
        top: top.max(0) as u32,
        width: (right - left).max(0) as u32,
        height: (bottom - top).max(0) as u32,
    };
    Ok((planes.width > 0 && planes.height > 0).then(|| crate::rgba_of_yuv(&planes, edge, turn)))
}
