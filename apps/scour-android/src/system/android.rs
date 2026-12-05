//! The phone's side, through Java: the JVM and the activity come from
//! `ndk-context`, which the activity's glue fills before `android_main`.

use jni::errors::{Error, Result};
use jni::objects::{JByteArray, JObject, JString};
use jni::{Env, JValue, JavaVM, jni_sig, jni_str};
use std::io;
use std::path::PathBuf;

/// Milliseconds a suggestion may take to arrive before it is not wanted.
const PATIENCE: i32 = 3000;

/// The app's own files folder, which nothing else can read.
pub(crate) fn home() -> PathBuf {
    on_context(|env, ctx| {
        let dir = env.call_method(ctx, jni_str!("getFilesDir"), jni_sig!("()Ljava/io/File;"), &[])?.l()?;
        let path = env.call_method(&dir, jni_str!("getAbsolutePath"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        text(env, &path)
    })
    .map(PathBuf::from)
    .unwrap_or_else(|_| std::env::temp_dir())
}

/// The phone's language, as a BCP-47 tag: `tr-TR`.
pub(crate) fn language() -> String {
    on_context(|env, _| {
        let locale = env
            .call_static_method(jni_str!("java/util/Locale"), jni_str!("getDefault"), jni_sig!("()Ljava/util/Locale;"), &[])?
            .l()?;
        let tag = env.call_method(&locale, jni_str!("toLanguageTag"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        text(env, &tag)
    })
    .unwrap_or_default()
}

/// The address in whatever opens it: the browser, or an app that claims it.
pub(crate) fn open(url: &str) -> io::Result<()> {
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
pub(crate) fn web_search(words: &str, fallback: &str) -> io::Result<()> {
    let asked = on_context(|env, ctx| {
        let action = env.new_string("android.intent.action.WEB_SEARCH")?;
        let intent =
            env.new_object(jni_str!("android/content/Intent"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&action)])?;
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
pub(crate) fn copy(content: &str) -> io::Result<()> {
    on_context(|env, ctx| {
        let name = env.new_string("clipboard")?;
        let board = env
            .call_method(ctx, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[JValue::Object(&name)])?
            .l()?;
        let (label, value) = (env.new_string("Scour")?, env.new_string(content)?);
        let clip = env
            .call_static_method(
                jni_str!("android/content/ClipData"),
                jni_str!("newPlainText"),
                jni_sig!("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"),
                &[JValue::Object(&label), JValue::Object(&value)],
            )?
            .l()?;
        env.call_method(&board, jni_str!("setPrimaryClip"), jni_sig!("(Landroid/content/ClipData;)V"), &[JValue::Object(&clip)])?;
        Ok(())
    })
}

/// One GET, on the calling thread: suggestions alone use it.
pub(crate) fn fetch(url: &str) -> io::Result<Vec<u8>> {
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
        let address = env.call_method(&uri, jni_str!("toURL"), jni_sig!("()Ljava/net/URL;"), &[])?.l()?;
        let conn = env.call_method(&address, jni_str!("openConnection"), jni_sig!("()Ljava/net/URLConnection;"), &[])?.l()?;
        env.call_method(&conn, jni_str!("setConnectTimeout"), jni_sig!("(I)V"), &[JValue::Int(PATIENCE)])?;
        env.call_method(&conn, jni_str!("setReadTimeout"), jni_sig!("(I)V"), &[JValue::Int(PATIENCE)])?;
        let stream = env.call_method(&conn, jni_str!("getInputStream"), jni_sig!("()Ljava/io/InputStream;"), &[])?.l()?;
        let bytes = env.call_method(&stream, jni_str!("readAllBytes"), jni_sig!("()[B"), &[])?.l()?;
        env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[])?;
        let bytes = env.cast_local::<JByteArray>(bytes)?;
        env.convert_byte_array(&bytes)
    })
}

fn start(env: &mut Env, ctx: &JObject, intent: &JObject) -> Result<()> {
    env.call_method(ctx, jni_str!("startActivity"), jni_sig!("(Landroid/content/Intent;)V"), &[JValue::Object(intent)])?;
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
    let s = env.call_method(obj, jni_str!("toString"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
    let s: JString = env.cast_local::<JString>(s)?;
    s.try_to_string(env)
}
