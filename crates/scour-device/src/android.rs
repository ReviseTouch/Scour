//! The phone's side, through Java: the JVM and the activity come from
//! `ndk-context`, which the activity's glue fills before `android_main`.

use crate::Volume;
use jni::errors::{Error, Result};
use jni::objects::{JObject, JObjectArray, JString};
use jni::{Env, JValue, JavaVM, jni_sig, jni_str};
use std::io;
use std::path::{Path, PathBuf};

mod contacts;
pub use contacts::*;
mod system;
pub use system::*;
mod media;
pub use media::*;
mod pick;
pub use pick::*;
mod bells;
pub use bells::*;
mod calls;
pub use calls::*;
mod texts;
pub use texts::*;

/// Milliseconds a suggestion may take to arrive before it is not wanted.
const PATIENCE: i32 = 3000;
/// `Intent.FLAG_GRANT_READ_URI_PERMISSION`: the app a file is handed to may
/// read it through the address, and only that.
const GRANT_READ: i32 = 0x0000_0001;
/// `Intent.FLAG_ACTIVITY_NEW_TASK`: what is started from the application
/// rather than an activity goes in a task of its own (`start`).
const NEW_TASK: i32 = 0x1000_0000;

/// The app's own files folder, which nothing else can read.
pub fn home() -> PathBuf {
    on_context(|env, ctx| {
        let dir = env
            .call_method(
                ctx,
                jni_str!("getFilesDir"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        text(env, &path)
    })
    .map(PathBuf::from)
    .unwrap_or_else(|_| std::env::temp_dir())
}

/// The phone's language, as a BCP-47 tag: `tr-TR`.
pub fn language() -> String {
    on_context(|env, _| {
        let locale = env
            .call_static_method(
                jni_str!("java/util/Locale"),
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/Locale;"),
                &[],
            )?
            .l()?;
        let tag = env
            .call_method(
                &locale,
                jni_str!("toLanguageTag"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        text(env, &tag)
    })
    .unwrap_or_default()
}

/// The address in whatever opens it: the browser, or an app that claims it.
pub fn open(url: &str) -> io::Result<()> {
    on_context(|env, ctx| {
        let text = env.new_string(url)?;
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&text)],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        start(env, ctx, &intent)
    })
}

/// The words to whatever answers a web search on this phone; the fallback
/// engine's page when nothing does.
pub fn web_search(words: &str, fallback: &str) -> io::Result<()> {
    let asked = on_context(|env, ctx| {
        let action = env.new_string("android.intent.action.WEB_SEARCH")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        let (key, value) = (env.new_string("query")?, env.new_string(words)?);
        env.call_method(
            &intent,
            jni_str!("putExtra"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&key), JValue::Object(&value)],
        )?;
        start(env, ctx, &intent)
    });
    asked.or_else(|_| open(fallback))
}

/// Onto the clipboard; Android shows its own note that it was copied.
pub fn copy(content: &str) -> io::Result<()> {
    on_context(|env, ctx| {
        let name = env.new_string("clipboard")?;
        let board = env
            .call_method(
                ctx,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let (label, value) = (env.new_string("Scour")?, env.new_string(content)?);
        let clip = env
            .call_static_method(
                jni_str!("android/content/ClipData"),
                jni_str!("newPlainText"),
                jni_sig!(
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"
                ),
                &[JValue::Object(&label), JValue::Object(&value)],
            )?
            .l()?;
        env.call_method(
            &board,
            jni_str!("setPrimaryClip"),
            jni_sig!("(Landroid/content/ClipData;)V"),
            &[JValue::Object(&clip)],
        )?;
        Ok(())
    })
}

/// On the charger: `BatteryManager.isCharging`, which is also true when the
/// battery is full and still plugged in. Not known counts as not.
pub fn charging() -> bool {
    on_context(|env, ctx| {
        let name = env.new_string("batterymanager")?;
        let battery = env
            .call_method(
                ctx,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        if battery.is_null() {
            return Ok(false);
        }
        env.call_method(&battery, jni_str!("isCharging"), jni_sig!("()Z"), &[])?
            .z()
    })
    .unwrap_or(false)
}

/// The keyboard told to start over on the field it types into. A text the
/// app changed itself — a word settled into a capsule, moved to another
/// row — is otherwise still the keyboard's word in progress, and the next
/// letter lands on the old word. Slint's one input view restarts the
/// keyboard only when the kind of field changes. Android hands the restart
/// to the view's own thread.
pub fn restart_input() {
    let Some(activity) = activity() else {
        return;
    };
    let r = on_context(|env, ctx| {
        // SAFETY: the glue's global reference to the activity, alive while
        // it is; a `JObject` does not delete it.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        let view = env
            .call_method(
                &activity,
                jni_str!("getCurrentFocus"),
                jni_sig!("()Landroid/view/View;"),
                &[],
            )?
            .l()?;
        if view.is_null() {
            return Ok(());
        }
        let name = env.new_string("input_method")?;
        let keyboard = env
            .call_method(
                ctx,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        env.call_method(
            &keyboard,
            jni_str!("restartInput"),
            jni_sig!("(Landroid/view/View;)V"),
            &[JValue::Object(&view)],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("scour: the keyboard was not started over: {e}");
    }
}

/// Where the activity is found: the glue's context is the application,
/// which has no focused view. Set by the app's door each time an activity
/// starts its thread: a process may outlive one, and the picker's may see a
/// second begin before the first is gone.
type Finder = Box<dyn Fn() -> *mut std::ffi::c_void + Send + Sync>;
static ACTIVITY: std::sync::RwLock<Option<Finder>> = std::sync::RwLock::new(None);

/// The app tells where its activity is (`AndroidApp::activity_as_ptr`).
pub fn set_activity(f: impl Fn() -> *mut std::ffi::c_void + Send + Sync + 'static) {
    *ACTIVITY.write().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(f));
}

/// The window's new surface has its first frame: the activity lets the
/// system take its start screen away now, not before (`Scour.java`).
pub fn drawn() {
    let Some(activity) = activity() else {
        return;
    };
    let _ = on_context(|env, _| {
        // SAFETY: the glue's global reference to the activity, alive while
        // it is; a `JObject` does not delete it.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        env.call_method(&activity, jni_str!("drawn"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// Java's garbage collected now, the bitmaps it alone frees with it.
pub fn collect() {
    let _ = on_context(|env, _| {
        let runtime = env
            .call_static_method(
                jni_str!("java/lang/Runtime"),
                jni_str!("getRuntime"),
                jni_sig!("()Ljava/lang/Runtime;"),
                &[],
            )?
            .l()?;
        env.call_method(&runtime, jni_str!("gc"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// The activity, while there is one.
fn activity() -> Option<*mut std::ffi::c_void> {
    ACTIVITY
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .map(|f| f())
        .filter(|p| !p.is_null())
}

/// One GET, on the calling thread: suggestions alone use it.
pub fn fetch(url: &str) -> io::Result<Vec<u8>> {
    on_context(|env, _| {
        let text = env.new_string(url)?;
        let uri = env
            .call_static_method(
                jni_str!("java/net/URI"),
                jni_str!("create"),
                jni_sig!("(Ljava/lang/String;)Ljava/net/URI;"),
                &[JValue::Object(&text)],
            )?
            .l()?;
        let address = env
            .call_method(&uri, jni_str!("toURL"), jni_sig!("()Ljava/net/URL;"), &[])?
            .l()?;
        let conn = env
            .call_method(
                &address,
                jni_str!("openConnection"),
                jni_sig!("()Ljava/net/URLConnection;"),
                &[],
            )?
            .l()?;
        env.call_method(
            &conn,
            jni_str!("setConnectTimeout"),
            jni_sig!("(I)V"),
            &[JValue::Int(PATIENCE)],
        )?;
        env.call_method(
            &conn,
            jni_str!("setReadTimeout"),
            jni_sig!("(I)V"),
            &[JValue::Int(PATIENCE)],
        )?;
        let stream = env
            .call_method(
                &conn,
                jni_str!("getInputStream"),
                jni_sig!("()Ljava/io/InputStream;"),
                &[],
            )?
            .l()?;
        // `readAllBytes` is Android 13; a read loop works from 11.
        let chunk = env.new_byte_array(8192)?;
        let mut buf = [0i8; 8192];
        let mut bytes = Vec::new();
        loop {
            let read = env
                .call_method(
                    &stream,
                    jni_str!("read"),
                    jni_sig!("([B)I"),
                    &[JValue::Object(&chunk)],
                )?
                .i()?;
            if read < 0 {
                break;
            }
            let part = &mut buf[..read as usize];
            chunk.get_region(env, 0, part)?;
            bytes.extend(part.iter().map(|&b| b as u8));
        }
        env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[])?;
        Ok(bytes)
    })
}

/// The app's folder on shared storage, `Android/data/…/files/bin`: on the
/// same disk as what is binned, removed with the app, and hidden from other
/// apps since Android 11.
pub fn bin_home() -> PathBuf {
    on_context(|env, ctx| {
        let none = JObject::null();
        let dir = env
            .call_method(
                ctx,
                jni_str!("getExternalFilesDir"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[JValue::Object(&none)],
            )?
            .l()?;
        file_path(env, &dir)
    })
    .map(|p| p.join("bin"))
    .unwrap_or_else(|_| home().join("bin"))
}

/// Where Android put the app's own programs, `lib/<abi>` out of the APK: the
/// one folder an app may run a file from.
pub fn programs() -> PathBuf {
    on_context(|env, ctx| {
        let info = env
            .call_method(
                ctx,
                jni_str!("getApplicationInfo"),
                jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
                &[],
            )?
            .l()?;
        let dir = env
            .get_field(
                &info,
                jni_str!("nativeLibraryDir"),
                jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        text(env, &dir)
    })
    .map(PathBuf::from)
    .unwrap_or_default()
}

/// Where members opened out of archives are written; Android empties it
/// when it needs room.
pub fn cache() -> PathBuf {
    on_context(|env, ctx| {
        let dir = env
            .call_method(
                ctx,
                jni_str!("getCacheDir"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        file_path(env, &dir)
    })
    .unwrap_or_else(|_| home().join("cache"))
}

/// The mounted disks, as `StorageManager` names them: the phone's own
/// storage first, then cards and sticks.
pub fn volumes() -> Vec<Volume> {
    on_context(|env, ctx| {
        let name = env.new_string("storage")?;
        let sm = env
            .call_method(
                ctx,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let list = env
            .call_method(
                &sm,
                jni_str!("getStorageVolumes"),
                jni_sig!("()Ljava/util/List;"),
                &[],
            )?
            .l()?;
        let n = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        let mut out = Vec::new();
        for i in 0..n {
            let one = env.with_local_frame(16, |env| -> Result<Option<Volume>> {
                let v = env
                    .call_method(
                        &list,
                        jni_str!("get"),
                        jni_sig!("(I)Ljava/lang/Object;"),
                        &[JValue::Int(i)],
                    )?
                    .l()?;
                let state = env
                    .call_method(
                        &v,
                        jni_str!("getState"),
                        jni_sig!("()Ljava/lang/String;"),
                        &[],
                    )?
                    .l()?;
                if text(env, &state)? != "mounted" {
                    return Ok(None);
                }
                let dir = env
                    .call_method(
                        &v,
                        jni_str!("getDirectory"),
                        jni_sig!("()Ljava/io/File;"),
                        &[],
                    )?
                    .l()?;
                if dir.is_null() {
                    return Ok(None);
                }
                let label = env
                    .call_method(
                        &v,
                        jni_str!("getDescription"),
                        jni_sig!("(Landroid/content/Context;)Ljava/lang/String;"),
                        &[JValue::Object(ctx)],
                    )?
                    .l()?;
                let removable = env
                    .call_method(&v, jni_str!("isRemovable"), jni_sig!("()Z"), &[])?
                    .z()?;
                Ok(Some(Volume {
                    label: text(env, &label)?,
                    path: file_path(env, &dir)?,
                    removable,
                }))
            })?;
            out.extend(one);
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// What MediaStore has counted of the changes on the volume `root` is the
/// top of: `MediaStore.getGeneration`, Android 11's. It moves when a file there
/// is made, renamed or deleted — not when one is written in place — and it is
/// kept across restarts, so a walk is needed when it has moved and not
/// otherwise. `None` for a path that is no volume's top.
pub fn media_generation(root: &Path) -> Option<u64> {
    let volume = crate::media_volume(root)?;
    on_context(|env, ctx| {
        let name = env.new_string(&volume)?;
        env.call_static_method(
            jni_str!("android/provider/MediaStore"),
            jni_str!("getGeneration"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;)J"),
            &[JValue::Object(ctx), JValue::Object(&name)],
        )?
        .j()
    })
    .ok()
    .and_then(|g| u64::try_from(g).ok())
}

/// Whether the person turned on All files access for the app.
pub fn all_files() -> bool {
    on_context(|env, _| {
        env.call_static_method(
            jni_str!("android/os/Environment"),
            jni_str!("isExternalStorageManager"),
            jni_sig!("()Z"),
            &[],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// The shared Download folder, where the person finds what an app wrote
/// for them; read and written with All files access.
pub fn downloads() -> PathBuf {
    on_context(|env, _| {
        let name = env.new_string("Download")?;
        let dir = env
            .call_static_method(
                jni_str!("android/os/Environment"),
                jni_str!("getExternalStoragePublicDirectory"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        text(env, &path)
    })
    .map(PathBuf::from)
    .unwrap_or_else(|_| PathBuf::from("/storage/emulated/0/Download"))
}

/// The system's page where All files access is turned on for this app.
pub fn ask_all_files() -> io::Result<()> {
    on_context(|env, ctx| {
        let package = env
            .call_method(
                ctx,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let package = text(env, &package)?;
        let own = intent_with_uri(
            env,
            "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION",
            &format!("package:{package}"),
        )?;
        let action = env.new_string("android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION")?;
        let list = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        // The app's own switch, where the system's settings answer it. HyperOS
        // hands it to its security centre, which has no switch: where the two
        // are answered by different apps, the list of every app's switch.
        let pm = env
            .call_method(
                ctx,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let by_own = answered_by(env, &pm, &own)?;
        let by_list = answered_by(env, &pm, &list)?;
        let intent = if by_own.is_some() && (by_own == by_list || by_list.is_none()) {
            own
        } else {
            list
        };
        start(env, ctx, &intent)
    })
}

/// The package whose activity would take `intent`, if one would.
fn answered_by(env: &mut Env, pm: &JObject, intent: &JObject) -> Result<Option<String>> {
    let info = env
        .call_method(
            pm,
            jni_str!("resolveActivity"),
            jni_sig!("(Landroid/content/Intent;I)Landroid/content/pm/ResolveInfo;"),
            &[JValue::Object(intent), JValue::Int(0)],
        )?
        .l()?;
    if info.is_null() {
        return Ok(None);
    }
    let activity = env
        .get_field(
            &info,
            jni_str!("activityInfo"),
            jni_sig!("Landroid/content/pm/ActivityInfo;"),
        )?
        .l()?;
    if activity.is_null() {
        return Ok(None);
    }
    let package = env
        .get_field(
            &activity,
            jni_str!("packageName"),
            jni_sig!("Ljava/lang/String;"),
        )?
        .l()?;
    Ok(Some(text(env, &package)?))
}

/// The system's picture of a file, at most `edge` pixels on its long side:
/// a photo turned upright, a film's frame, a song's cover. `ThumbnailUtils`
/// reads the file itself, so a file MediaStore has not seen yet has one too.
pub fn picture_of(path: &Path, media: crate::Media, edge: u32) -> Option<crate::Picture> {
    on_context(|env, _| {
        let name = env.new_string(path.to_string_lossy().as_ref())?;
        let file = env.new_object(
            jni_str!("java/io/File"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&name)],
        )?;
        let edge = i32::try_from(edge).unwrap_or(512);
        let size = env.new_object(
            jni_str!("android/util/Size"),
            jni_sig!("(II)V"),
            &[JValue::Int(edge), JValue::Int(edge)],
        )?;
        let none = JObject::null();
        let method = match media {
            crate::Media::Image => jni_str!("createImageThumbnail"),
            crate::Media::Video => jni_str!("createVideoThumbnail"),
            crate::Media::Audio => jni_str!("createAudioThumbnail"),
        };
        let bitmap = env
            .call_static_method(
                jni_str!("android/media/ThumbnailUtils"),
                method,
                jni_sig!("(Ljava/io/File;Landroid/util/Size;Landroid/os/CancellationSignal;)Landroid/graphics/Bitmap;"),
                &[JValue::Object(&file), JValue::Object(&size), JValue::Object(&none)],
            )?
            .l()?;
        pixels(env, &bitmap)
    })
    .ok()
    .flatten()
}

/// A picture as the system's own lossy WebP, a few kilobytes: for keeping
/// what was made, not for drawing.
pub fn webp(picture: &crate::Picture) -> Option<Vec<u8>> {
    let n = (picture.width as usize) * (picture.height as usize);
    if n == 0 || picture.rgba.len() < n * 4 {
        return None;
    }
    let argb: Vec<i32> = picture
        .rgba
        .chunks_exact(4)
        .map(|p| {
            (u32::from(p[3]) << 24 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]))
                as i32
        })
        .collect();
    on_context(|env, _| {
        let ints = env.new_int_array(n)?;
        ints.set_region(env, 0, &argb)?;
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
                jni_sig!("([IIILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;"),
                &[
                    JValue::Object(&ints),
                    JValue::Int(picture.width as i32),
                    JValue::Int(picture.height as i32),
                    JValue::Object(&config),
                ],
            )?
            .l()?;
        let format = env
            .get_static_field(
                jni_str!("android/graphics/Bitmap$CompressFormat"),
                jni_str!("WEBP_LOSSY"),
                jni_sig!("Landroid/graphics/Bitmap$CompressFormat;"),
            )?
            .l()?;
        let stream = env.new_object(
            jni_str!("java/io/ByteArrayOutputStream"),
            jni_sig!("()V"),
            &[],
        )?;
        let done = env
            .call_method(
                &bitmap,
                jni_str!("compress"),
                jni_sig!("(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z"),
                &[
                    JValue::Object(&format),
                    JValue::Int(80),
                    JValue::Object(&stream),
                ],
            )?
            .z()?;
        env.call_method(&bitmap, jni_str!("recycle"), jni_sig!("()V"), &[])?;
        if !done {
            return Ok(None);
        }
        let array = env
            .call_method(&stream, jni_str!("toByteArray"), jni_sig!("()[B"), &[])?
            .l()?;
        let array = env.cast_local::<jni::objects::JByteArray>(array)?;
        let mut bytes = vec![0i8; array.len(env)?];
        array.get_region(env, 0, &mut bytes)?;
        Ok(Some(bytes.into_iter().map(|b| b as u8).collect()))
    })
    .ok()
    .flatten()
}

/// A picture kept by [`webp`], read back.
pub fn unwebp(bytes: &[u8]) -> Option<crate::Picture> {
    on_context(|env, _| {
        let array = env.byte_array_from_slice(bytes)?;
        let bitmap = env
            .call_static_method(
                jni_str!("android/graphics/BitmapFactory"),
                jni_str!("decodeByteArray"),
                jni_sig!("([BII)Landroid/graphics/Bitmap;"),
                &[
                    JValue::Object(&array),
                    JValue::Int(0),
                    JValue::Int(bytes.len() as i32),
                ],
            )?
            .l()?;
        pixels(env, &bitmap)
    })
    .ok()
    .flatten()
}

/// How many pages a PDF has, as Android's own renderer counts them.
pub fn pdf_pages(path: &Path) -> Option<u32> {
    on_context(|env, _| {
        let Some(renderer) = pdf_renderer(env, path)? else {
            return Ok(None);
        };
        let n = env
            .call_method(&renderer, jni_str!("getPageCount"), jni_sig!("()I"), &[])?
            .i()?;
        env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
        Ok(u32::try_from(n).ok())
    })
    .ok()
    .flatten()
}

/// Page `page` of a PDF, counted from zero, drawn `width` pixels wide on
/// white, by Android's own renderer.
pub fn pdf_page(path: &Path, page: u32, width: u32) -> Option<crate::Picture> {
    on_context(|env, _| {
        let Some(renderer) = pdf_renderer(env, path)? else {
            return Ok(None);
        };
        let drawn = draw_page(env, &renderer, page, width);
        env.call_method(&renderer, jni_str!("close"), jni_sig!("()V"), &[])?;
        drawn
    })
    .ok()
    .flatten()
}

fn pdf_renderer<'local>(env: &mut Env<'local>, path: &Path) -> Result<Option<JObject<'local>>> {
    let name = env.new_string(path.to_string_lossy().as_ref())?;
    let file = env.new_object(
        jni_str!("java/io/File"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(&name)],
    )?;
    // `ParcelFileDescriptor.MODE_READ_ONLY`.
    const READ_ONLY: i32 = 0x1000_0000;
    let fd = env
        .call_static_method(
            jni_str!("android/os/ParcelFileDescriptor"),
            jni_str!("open"),
            jni_sig!("(Ljava/io/File;I)Landroid/os/ParcelFileDescriptor;"),
            &[JValue::Object(&file), JValue::Int(READ_ONLY)],
        )?
        .l()?;
    // A damaged or locked PDF throws here; the caller clears it and has none.
    let renderer = env.new_object(
        jni_str!("android/graphics/pdf/PdfRenderer"),
        jni_sig!("(Landroid/os/ParcelFileDescriptor;)V"),
        &[JValue::Object(&fd)],
    )?;
    Ok(Some(renderer))
}

fn draw_page(
    env: &mut Env,
    renderer: &JObject,
    page: u32,
    width: u32,
) -> Result<Option<crate::Picture>> {
    let count = env
        .call_method(renderer, jni_str!("getPageCount"), jni_sig!("()I"), &[])?
        .i()?;
    let at = i32::try_from(page).unwrap_or(i32::MAX);
    if at >= count {
        return Ok(None);
    }
    let sheet = env
        .call_method(
            renderer,
            jni_str!("openPage"),
            jni_sig!("(I)Landroid/graphics/pdf/PdfRenderer$Page;"),
            &[JValue::Int(at)],
        )?
        .l()?;
    let w = env
        .call_method(&sheet, jni_str!("getWidth"), jni_sig!("()I"), &[])?
        .i()?;
    let h = env
        .call_method(&sheet, jni_str!("getHeight"), jni_sig!("()I"), &[])?
        .i()?;
    let width = i32::try_from(width).unwrap_or(1080).max(1);
    let height = ((h.max(1) as i64 * width as i64) / w.max(1) as i64).clamp(1, 20_000) as i32;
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
                JValue::Int(width),
                JValue::Int(height),
                JValue::Object(&config),
            ],
        )?
        .l()?;
    // A page is drawn on nothing: white behind it, as paper.
    env.call_method(
        &bitmap,
        jni_str!("eraseColor"),
        jni_sig!("(I)V"),
        &[JValue::Int(-1)],
    )?;
    let none = JObject::null();
    // `Page.RENDER_MODE_FOR_DISPLAY`.
    env.call_method(
        &sheet,
        jni_str!("render"),
        jni_sig!("(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Matrix;I)V"),
        &[
            JValue::Object(&bitmap),
            JValue::Object(&none),
            JValue::Object(&none),
            JValue::Int(1),
        ],
    )?;
    env.call_method(&sheet, jni_str!("close"), jni_sig!("()V"), &[])?;
    pixels(env, &bitmap)
}

/// A bitmap's pixels, straight RGBA; the bitmap recycled after.
fn pixels(env: &mut Env, bitmap: &JObject) -> Result<Option<crate::Picture>> {
    if bitmap.is_null() {
        return Ok(None);
    }
    let w = env
        .call_method(bitmap, jni_str!("getWidth"), jni_sig!("()I"), &[])?
        .i()?;
    let h = env
        .call_method(bitmap, jni_str!("getHeight"), jni_sig!("()I"), &[])?
        .i()?;
    if w <= 0 || h <= 0 {
        return Ok(None);
    }
    let n = (w as usize) * (h as usize);
    let ints = env.new_int_array(n)?;
    // `getPixels` answers in straight ARGB whatever the bitmap holds.
    env.call_method(
        bitmap,
        jni_str!("getPixels"),
        jni_sig!("([IIIIIII)V"),
        &[
            JValue::Object(&ints),
            JValue::Int(0),
            JValue::Int(w),
            JValue::Int(0),
            JValue::Int(0),
            JValue::Int(w),
            JValue::Int(h),
        ],
    )?;
    let mut argb = vec![0i32; n];
    ints.get_region(env, 0, &mut argb)?;
    env.call_method(bitmap, jni_str!("recycle"), jni_sig!("()V"), &[])?;
    let mut rgba = Vec::with_capacity(n * 4);
    for p in argb {
        let p = p as u32;
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
    }
    Ok(Some(crate::Picture {
        width: w as u32,
        height: h as u32,
        rgba,
    }))
}

/// The file in the app that opens its kind, through MediaStore's address
/// for it: a `file://` address is refused since Android 7, and MediaStore's
/// needs no provider of the app's own. A file MediaStore has not seen yet is
/// handed to its scanner and reported not found; the next try finds it.
pub fn open_file(path: &Path) -> io::Result<()> {
    let opened = on_context(|env, ctx| {
        let Some(uri) = media_uri(env, ctx, path)? else {
            return Ok(false);
        };
        let mime = mime_of(env, path)?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        env.call_method(
            &intent,
            jni_str!("setDataAndType"),
            jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&uri), JValue::Object(&mime)],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(GRANT_READ)],
        )?;
        start(env, ctx, &intent)?;
        Ok(true)
    })?;
    if opened {
        Ok(())
    } else {
        scanned(&[path.to_path_buf()]);
        Err(io::ErrorKind::NotFound.into())
    }
}

/// The file in an app the person picks each time: the system's chooser
/// over what opens its kind, `title` at its head.
pub fn open_with(path: &Path, title: &str) -> io::Result<()> {
    let opened = on_context(|env, ctx| {
        let Some(uri) = media_uri(env, ctx, path)? else {
            return Ok(false);
        };
        let mime = mime_of(env, path)?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        env.call_method(
            &intent,
            jni_str!("setDataAndType"),
            jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&uri), JValue::Object(&mime)],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(GRANT_READ)],
        )?;
        let title = env.new_string(title)?;
        let chooser = env
            .call_static_method(
                jni_str!("android/content/Intent"),
                jni_str!("createChooser"),
                jni_sig!(
                    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;"
                ),
                &[JValue::Object(&intent), JValue::Object(&title)],
            )?
            .l()?;
        env.call_method(
            &chooser,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(GRANT_READ)],
        )?;
        start(env, ctx, &chooser)?;
        Ok(true)
    })?;
    if opened {
        Ok(())
    } else {
        scanned(&[path.to_path_buf()]);
        Err(io::ErrorKind::NotFound.into())
    }
}

/// The system's share sheet with the files, by their MediaStore addresses;
/// those MediaStore does not know are queued for scanning.
pub fn share(paths: &[PathBuf]) -> io::Result<()> {
    let shared = on_context(|env, ctx| {
        let list = env.new_object(jni_str!("java/util/ArrayList"), jni_sig!("()V"), &[])?;
        let mut kinds = Vec::new();
        let mut clip: Option<JObject> = None;
        let label = env.new_string("Scour")?;
        for path in paths {
            if !path.is_file() {
                continue;
            }
            if let Some(uri) = media_uri(env, ctx, path)? {
                env.call_method(
                    &list,
                    jni_str!("add"),
                    jni_sig!("(Ljava/lang/Object;)Z"),
                    &[JValue::Object(&uri)],
                )?;
                match &clip {
                    None => {
                        let c = env
                            .call_static_method(
                                jni_str!("android/content/ClipData"),
                                jni_str!("newRawUri"),
                                jni_sig!(
                                    "(Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;"
                                ),
                                &[JValue::Object(&label), JValue::Object(&uri)],
                            )?
                            .l()?;
                        clip = Some(c);
                    }
                    Some(c) => {
                        let item = env.new_object(
                            jni_str!("android/content/ClipData$Item"),
                            jni_sig!("(Landroid/net/Uri;)V"),
                            &[JValue::Object(&uri)],
                        )?;
                        env.call_method(
                            c,
                            jni_str!("addItem"),
                            jni_sig!("(Landroid/content/ClipData$Item;)V"),
                            &[JValue::Object(&item)],
                        )?;
                    }
                }
                let mime = mime_of(env, path)?;
                kinds.push(text(env, &mime)?);
            }
        }
        let n = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        if n == 0 {
            return Ok(false);
        }
        let one_kind = kinds.windows(2).all(|w| w[0] == w[1]);
        let action = env.new_string(if n == 1 {
            "android.intent.action.SEND"
        } else {
            "android.intent.action.SEND_MULTIPLE"
        })?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        let kind = env.new_string(if one_kind { kinds[0].as_str() } else { "*/*" })?;
        env.call_method(
            &intent,
            jni_str!("setType"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&kind)],
        )?;
        let key = env.new_string("android.intent.extra.STREAM")?;
        if n == 1 {
            let uri = env
                .call_method(
                    &list,
                    jni_str!("get"),
                    jni_sig!("(I)Ljava/lang/Object;"),
                    &[JValue::Int(0)],
                )?
                .l()?;
            env.call_method(
                &intent,
                jni_str!("putExtra"),
                jni_sig!("(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;"),
                &[JValue::Object(&key), JValue::Object(&uri)],
            )?;
        } else {
            env.call_method(
                &intent,
                jni_str!("putParcelableArrayListExtra"),
                jni_sig!("(Ljava/lang/String;Ljava/util/ArrayList;)Landroid/content/Intent;"),
                &[JValue::Object(&key), JValue::Object(&list)],
            )?;
        }
        if let Some(c) = &clip {
            env.call_method(
                &intent,
                jni_str!("setClipData"),
                jni_sig!("(Landroid/content/ClipData;)V"),
                &[JValue::Object(c)],
            )?;
        }
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(GRANT_READ)],
        )?;
        let none = JObject::null();
        let chooser = env
            .call_static_method(
                jni_str!("android/content/Intent"),
                jni_str!("createChooser"),
                jni_sig!(
                    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;"
                ),
                &[JValue::Object(&intent), JValue::Object(&none)],
            )?
            .l()?;
        env.call_method(
            &chooser,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(GRANT_READ)],
        )?;
        start(env, ctx, &chooser)?;
        Ok(true)
    })?;
    if shared {
        Ok(())
    } else {
        scanned(paths);
        Err(io::ErrorKind::NotFound.into())
    }
}

/// Tells MediaStore the files changed, so the gallery and other apps agree
/// with what was copied, moved or renamed.
pub fn scanned(paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let _ = on_context(|env, ctx| {
        let array = strings(env, paths.iter().map(|p| p.to_string_lossy().into_owned()))?;
        let none = JObject::null();
        env.call_static_method(
            jni_str!("android/media/MediaScannerConnection"),
            jni_str!("scanFile"),
            jni_sig!("(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V"),
            &[JValue::Object(ctx), JValue::Object(&array), JValue::Object(&none), JValue::Object(&none)],
        )?;
        Ok(())
    });
}

/// MediaStore's address for a file, looked up by its path.
fn media_uri<'local>(
    env: &mut Env<'local>,
    ctx: &JObject,
    path: &Path,
) -> Result<Option<JObject<'local>>> {
    let resolver = env
        .call_method(
            ctx,
            jni_str!("getContentResolver"),
            jni_sig!("()Landroid/content/ContentResolver;"),
            &[],
        )?
        .l()?;
    let volume = env.new_string("external")?;
    let base = env
        .call_static_method(
            jni_str!("android/provider/MediaStore$Files"),
            jni_str!("getContentUri"),
            jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
            &[JValue::Object(&volume)],
        )?
        .l()?;
    let columns = strings(env, ["_id".to_owned()])?;
    let wanted = env.new_string("_data=?")?;
    let args = strings(env, [path.to_string_lossy().into_owned()])?;
    let none = JObject::null();
    let cursor = env
        .call_method(
            &resolver,
            jni_str!("query"),
            jni_sig!("(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;"),
            &[JValue::Object(&base), JValue::Object(&columns), JValue::Object(&wanted), JValue::Object(&args), JValue::Object(&none)],
        )?
        .l()?;
    if cursor.is_null() {
        return Ok(None);
    }
    let found = env
        .call_method(&cursor, jni_str!("moveToFirst"), jni_sig!("()Z"), &[])?
        .z()?;
    let id = if found {
        Some(
            env.call_method(
                &cursor,
                jni_str!("getLong"),
                jni_sig!("(I)J"),
                &[JValue::Int(0)],
            )?
            .j()?,
        )
    } else {
        None
    };
    env.call_method(&cursor, jni_str!("close"), jni_sig!("()V"), &[])?;
    let Some(id) = id else { return Ok(None) };
    let uri = env
        .call_static_method(
            jni_str!("android/content/ContentUris"),
            jni_str!("withAppendedId"),
            jni_sig!("(Landroid/net/Uri;J)Landroid/net/Uri;"),
            &[JValue::Object(&base), JValue::Long(id)],
        )?
        .l()?;
    Ok(Some(uri))
}

/// The media type Android knows for the file's extension, `*/*` without one.
fn mime_of<'local>(env: &mut Env<'local>, path: &Path) -> Result<JObject<'local>> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let map = env
        .call_static_method(
            jni_str!("android/webkit/MimeTypeMap"),
            jni_str!("getSingleton"),
            jni_sig!("()Landroid/webkit/MimeTypeMap;"),
            &[],
        )?
        .l()?;
    let ext = env.new_string(ext)?;
    let mime = env
        .call_method(
            &map,
            jni_str!("getMimeTypeFromExtension"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(&ext)],
        )?
        .l()?;
    if mime.is_null() {
        Ok(env.new_string("*/*")?.into())
    } else {
        Ok(mime)
    }
}

fn strings<'local>(
    env: &mut Env<'local>,
    items: impl IntoIterator<Item = String>,
) -> Result<JObjectArray<'local>> {
    let items: Vec<String> = items.into_iter().collect();
    let none = JObject::null();
    let array = env.new_object_array(items.len() as i32, jni_str!("java/lang/String"), &none)?;
    for (i, item) in items.iter().enumerate() {
        let s = env.new_string(item)?;
        array.set_element(env, i, &s)?;
    }
    Ok(array)
}

fn intent_with_uri<'local>(
    env: &mut Env<'local>,
    action: &str,
    address: &str,
) -> Result<JObject<'local>> {
    let text = env.new_string(address)?;
    let uri = env
        .call_static_method(
            jni_str!("android/net/Uri"),
            jni_str!("parse"),
            jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
            &[JValue::Object(&text)],
        )?
        .l()?;
    let action = env.new_string(action)?;
    env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
        &[JValue::Object(&action), JValue::Object(&uri)],
    )
}

fn file_path(env: &mut Env, file: &JObject) -> Result<PathBuf> {
    let path = env
        .call_method(
            file,
            jni_str!("getAbsolutePath"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    Ok(PathBuf::from(text(env, &path)?))
}

/// Starts `intent` from the application, which `ndk_context` holds rather
/// than the activity: so in a task of its own. Stock Android throws without
/// `FLAG_ACTIVITY_NEW_TASK` (HyperOS lets it pass), and `on_context` clears
/// the throw unseen — on a Redmi's AOSP the All files button did nothing.
fn start(env: &mut Env, ctx: &JObject, intent: &JObject) -> Result<()> {
    if let Some(act) = activity() {
        // SAFETY: global reference to the live NativeActivity owned by the glue.
        let activity = unsafe { JObject::from_raw(env, act.cast()) };
        env.call_method(
            &activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(intent)],
        )?;
        return Ok(());
    }
    env.call_method(
        intent,
        jni_str!("addFlags"),
        jni_sig!("(I)Landroid/content/Intent;"),
        &[JValue::Int(NEW_TASK)],
    )?;
    env.call_method(
        ctx,
        jni_str!("startActivity"),
        jni_sig!("(Landroid/content/Intent;)V"),
        &[JValue::Object(intent)],
    )?;
    Ok(())
}

/// Runs `f` on this thread attached to the VM, with the application context.
/// Any pending Java exception is cleared and logged.
fn on_context<T>(f: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> io::Result<T> {
    let ctx = ndk_context::android_context();
    if ctx.vm().is_null() || ctx.context().is_null() {
        return Err(io::ErrorKind::NotConnected.into());
    }
    // SAFETY: both pointers were set by the activity's glue and live as long as the process.
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: a global reference owned by the glue; a `JObject` does not delete it.
        let context = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        let out = f(env, &context);
        if env.exception_check() {
            let exc = env.exception_occurred();
            env.exception_clear();
            if let Some(exc) = exc
                && !exc.is_null()
                && let Ok(msg) = text(env, &exc)
            {
                eprintln!("scour: jni exception: {msg}");
            }
        }
        out
    })
    .map_err(|e: Error| io::Error::other(e.to_string()))
}

fn text(env: &mut Env, obj: &JObject) -> Result<String> {
    let s = env
        .call_method(
            obj,
            jni_str!("toString"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let s: JString = env.cast_local::<JString>(s)?;
    s.try_to_string(env)
}
