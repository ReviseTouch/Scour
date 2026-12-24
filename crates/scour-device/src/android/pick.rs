//! Scour as another app's file picker: what the asking app wants, read from
//! the picker activity's intent, and the files given back by addresses of
//! Scour's own provider (`Given.java`), readable by that app alone.

use super::contacts::on_activity;
use super::text;
use crate::Asked;
use jni::errors::Result;
use jni::objects::{JObject, JObjectArray};
use jni::{Env, JValue, jni_sig, jni_str};
use std::io;
use std::path::{Path, PathBuf};

const GET_CONTENT: &str = "android.intent.action.GET_CONTENT";
const OPEN_DOCUMENT: &str = "android.intent.action.OPEN_DOCUMENT";
const PICK: &str = "android.intent.action.PICK";
/// `Activity.RESULT_OK`, `Activity.RESULT_CANCELED`.
const OK: i32 = -1;
const CANCELED: i32 = 0;
/// `FLAG_GRANT_READ_URI_PERMISSION`, `FLAG_GRANT_PERSISTABLE_URI_PERMISSION`.
const GRANT_READ: i32 = 0x0000_0001;
const GRANT_KEPT: i32 = 0x0000_0040;

/// What the activity was started to pick, when it was started to pick.
pub fn asked() -> Option<Asked> {
    on_activity(|env, activity| {
        let intent = env
            .call_method(
                activity,
                jni_str!("getIntent"),
                jni_sig!("()Landroid/content/Intent;"),
                &[],
            )?
            .l()?;
        if intent.is_null() {
            return Ok(None);
        }
        let action = env
            .call_method(
                &intent,
                jni_str!("getAction"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let action = if action.is_null() {
            None
        } else {
            Some(text(env, &action)?)
        };
        if !matches!(action.as_deref(), Some(GET_CONTENT | OPEN_DOCUMENT | PICK)) {
            return Ok(None);
        }
        let key = env.new_string("android.intent.extra.MIME_TYPES")?;
        let listed = env
            .call_method(
                &intent,
                jni_str!("getStringArrayExtra"),
                jni_sig!("(Ljava/lang/String;)[Ljava/lang/String;"),
                &[JValue::Object(&key)],
            )?
            .l()?;
        let mut types = Vec::new();
        if !listed.is_null() {
            let listed = env.cast_local::<JObjectArray>(listed)?;
            for i in 0..listed.len(env)? {
                let t = listed.get_element(env, i)?;
                if !t.is_null() {
                    types.push(text(env, &t)?);
                }
            }
        }
        if types.is_empty() {
            // A PICK names a folder of MediaStore's, whose type the system
            // resolves: `vnd.android.cursor.dir/image`.
            let resolver = env
                .call_method(
                    activity,
                    jni_str!("getContentResolver"),
                    jni_sig!("()Landroid/content/ContentResolver;"),
                    &[],
                )?
                .l()?;
            let ty = env
                .call_method(
                    &intent,
                    jni_str!("resolveType"),
                    jni_sig!("(Landroid/content/ContentResolver;)Ljava/lang/String;"),
                    &[JValue::Object(&resolver)],
                )?
                .l()?;
            if !ty.is_null() {
                types.push(text(env, &ty)?);
            }
        }
        let key = env.new_string("android.intent.extra.ALLOW_MULTIPLE")?;
        let many = env
            .call_method(
                &intent,
                jni_str!("getBooleanExtra"),
                jni_sig!("(Ljava/lang/String;Z)Z"),
                &[JValue::Object(&key), JValue::Bool(false)],
            )?
            .z()?;
        let from = caller(env, activity).unwrap_or_default();
        Ok(Some(Asked {
            document: action.as_deref() == Some(OPEN_DOCUMENT),
            types,
            many,
            from,
        }))
    })
    .ok()
    .flatten()
}

/// The files to the asking app, and the picker closed. Each by an address
/// of Scour's provider; the app may read those, and nothing else.
pub fn give(paths: &[PathBuf], document: bool) -> io::Result<()> {
    on_activity(|env, activity| {
        let package = env
            .call_method(
                activity,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let authority = format!("{}.files", text(env, &package)?);
        let intent = env.new_object(jni_str!("android/content/Intent"), jni_sig!("()V"), &[])?;
        let mut uris = Vec::new();
        for path in paths {
            uris.push(address(env, &authority, path)?);
        }
        match uris.as_slice() {
            [] => {}
            [one] => {
                env.call_method(
                    &intent,
                    jni_str!("setData"),
                    jni_sig!("(Landroid/net/Uri;)Landroid/content/Intent;"),
                    &[JValue::Object(one)],
                )?;
            }
            [first, rest @ ..] => {
                // Several go as a clip, as the system's own picker gives them.
                let none = JObject::null();
                let types = env.new_object_array(1, jni_str!("java/lang/String"), &none)?;
                let any = env.new_string("*/*")?;
                types.set_element(env, 0, &any)?;
                let item = clip_item(env, first)?;
                let clip = env.new_object(
                    jni_str!("android/content/ClipData"),
                    jni_sig!("(Ljava/lang/CharSequence;[Ljava/lang/String;Landroid/content/ClipData$Item;)V"),
                    &[JValue::Object(&none), JValue::Object(&types), JValue::Object(&item)],
                )?;
                for uri in rest {
                    let item = clip_item(env, uri)?;
                    env.call_method(
                        &clip,
                        jni_str!("addItem"),
                        jni_sig!("(Landroid/content/ClipData$Item;)V"),
                        &[JValue::Object(&item)],
                    )?;
                }
                env.call_method(
                    &intent,
                    jni_str!("setClipData"),
                    jni_sig!("(Landroid/content/ClipData;)V"),
                    &[JValue::Object(&clip)],
                )?;
            }
        }
        let flags = if document {
            GRANT_READ | GRANT_KEPT
        } else {
            GRANT_READ
        };
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(flags)],
        )?;
        let code = if uris.is_empty() { CANCELED } else { OK };
        env.call_method(
            activity,
            jni_str!("setResult"),
            jni_sig!("(ILandroid/content/Intent;)V"),
            &[JValue::Int(code), JValue::Object(&intent)],
        )?;
        env.call_method(activity, jni_str!("finish"), jni_sig!("()V"), &[])?;
        Ok(())
    })
}

/// Nothing given: the asking app hears the picker was cancelled.
pub fn give_nothing() {
    let r = on_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setResult"),
            jni_sig!("(I)V"),
            &[JValue::Int(CANCELED)],
        )?;
        env.call_method(activity, jni_str!("finish"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("scour: the picker did not close: {e}");
    }
}

/// The extension Android knows for a media type: `pdf` for
/// `application/pdf`.
pub fn extension_of(mime: &str) -> Option<String> {
    on_activity(|env, _| {
        let map = env
            .call_static_method(
                jni_str!("android/webkit/MimeTypeMap"),
                jni_str!("getSingleton"),
                jni_sig!("()Landroid/webkit/MimeTypeMap;"),
                &[],
            )?
            .l()?;
        let mime = env.new_string(mime)?;
        let ext = env
            .call_method(
                &map,
                jni_str!("getExtensionFromMimeType"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&mime)],
            )?
            .l()?;
        if ext.is_null() {
            Ok(None)
        } else {
            Ok(Some(text(env, &ext)?))
        }
    })
    .ok()
    .flatten()
}

/// `content://<authority>/storage/emulated/0/…`: the path, each part
/// encoded, after Scour's authority.
fn address<'l>(env: &mut Env<'l>, authority: &str, path: &Path) -> Result<JObject<'l>> {
    let builder = env.new_object(jni_str!("android/net/Uri$Builder"), jni_sig!("()V"), &[])?;
    let scheme = env.new_string("content")?;
    env.call_method(
        &builder,
        jni_str!("scheme"),
        jni_sig!("(Ljava/lang/String;)Landroid/net/Uri$Builder;"),
        &[JValue::Object(&scheme)],
    )?;
    let authority = env.new_string(authority)?;
    env.call_method(
        &builder,
        jni_str!("authority"),
        jni_sig!("(Ljava/lang/String;)Landroid/net/Uri$Builder;"),
        &[JValue::Object(&authority)],
    )?;
    let path = env.new_string(path.to_string_lossy().as_ref())?;
    env.call_method(
        &builder,
        jni_str!("path"),
        jni_sig!("(Ljava/lang/String;)Landroid/net/Uri$Builder;"),
        &[JValue::Object(&path)],
    )?;
    env.call_method(
        &builder,
        jni_str!("build"),
        jni_sig!("()Landroid/net/Uri;"),
        &[],
    )?
    .l()
}

fn clip_item<'l>(env: &mut Env<'l>, uri: &JObject) -> Result<JObject<'l>> {
    env.new_object(
        jni_str!("android/content/ClipData$Item"),
        jni_sig!("(Landroid/net/Uri;)V"),
        &[JValue::Object(uri)],
    )
}

/// The asking app's name: the package the result goes to, as its launcher
/// label reads.
fn caller(env: &mut Env, activity: &JObject) -> Result<String> {
    let package = env
        .call_method(
            activity,
            jni_str!("getCallingPackage"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    if package.is_null() {
        return Ok(String::new());
    }
    let manager = env
        .call_method(
            activity,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?
        .l()?;
    let info = env.call_method(
        &manager,
        jni_str!("getApplicationInfo"),
        jni_sig!("(Ljava/lang/String;I)Landroid/content/pm/ApplicationInfo;"),
        &[JValue::Object(&package), JValue::Int(0)],
    );
    let Ok(info) = info.and_then(|v| v.l()) else {
        // Not visible to Scour: the package's own name is all there is.
        if env.exception_check() {
            env.exception_clear();
        }
        return text(env, &package);
    };
    let label = env
        .call_method(
            &manager,
            jni_str!("getApplicationLabel"),
            jni_sig!("(Landroid/content/pm/ApplicationInfo;)Ljava/lang/CharSequence;"),
            &[JValue::Object(&info)],
        )?
        .l()?;
    text(env, &label)
}
