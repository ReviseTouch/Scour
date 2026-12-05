//! The phone's side, through Java: the JVM and the activity come from
//! `ndk-context`, which the activity's glue fills before `android_main`.

use crate::Volume;
use jni::errors::{Error, Result};
use jni::objects::{JObject, JObjectArray, JString};
use jni::{Env, JValue, JavaVM, jni_sig, jni_str};
use std::io;
use std::path::{Path, PathBuf};

/// Milliseconds a suggestion may take to arrive before it is not wanted.
const PATIENCE: i32 = 3000;
/// `Intent.FLAG_GRANT_READ_URI_PERMISSION`: the app a file is handed to may
/// read it through the address, and only that.
const GRANT_READ: i32 = 0x0000_0001;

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
        let intent = intent_with_uri(
            env,
            "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION",
            &format!("package:{package}"),
        )?;
        start(env, ctx, &intent)
    })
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

/// The system's share sheet with the files, by their MediaStore addresses;
/// those MediaStore does not know are left out.
pub fn share(paths: &[PathBuf]) -> io::Result<()> {
    on_context(|env, ctx| {
        let list = env.new_object(jni_str!("java/util/ArrayList"), jni_sig!("()V"), &[])?;
        let mut kinds = Vec::new();
        for path in paths {
            if let Some(uri) = media_uri(env, ctx, path)? {
                env.call_method(
                    &list,
                    jni_str!("add"),
                    jni_sig!("(Ljava/lang/Object;)Z"),
                    &[JValue::Object(&uri)],
                )?;
                let mime = mime_of(env, path)?;
                kinds.push(text(env, &mime)?);
            }
        }
        let n = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        if n == 0 {
            return Ok(());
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
        start(env, ctx, &chooser)
    })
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

fn start(env: &mut Env, ctx: &JObject, intent: &JObject) -> Result<()> {
    env.call_method(
        ctx,
        jni_str!("startActivity"),
        jni_sig!("(Landroid/content/Intent;)V"),
        &[JValue::Object(intent)],
    )?;
    Ok(())
}

/// Runs `f` on this thread attached to the VM, with the activity. A Java
/// exception is cleared and returned as an error.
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
            env.exception_clear();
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
