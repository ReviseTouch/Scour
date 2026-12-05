//! Android: the launcher's list from `PackageManager`, each started by its
//! component. The JVM and the context come from `ndk-context`, which the
//! activity's glue fills; the manifest's `<queries>` makes the list visible.

use crate::{App, From, Start};
use jni::errors::{Error, Result};
use jni::objects::{JObject, JString};
use jni::{Env, JValue, JavaVM, jni_sig, jni_str};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Pixels of a cached icon's side: 48 dp at the densest screens.
const ICON: i32 = 144;
const NEW_TASK: i32 = 0x1000_0000;
const RESET_TASK_IF_NEEDED: i32 = 0x0020_0000;

pub(crate) fn installed() -> Vec<App> {
    on_context(list).unwrap_or_default()
}

/// Every package this app may see, with its first install: one question
/// to the system, not one an application.
pub(crate) fn first_installed() -> HashMap<String, i64> {
    on_context(|env, ctx| {
        let pm = env
            .call_method(
                ctx,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let found = env
            .call_method(
                &pm,
                jni_str!("getInstalledPackages"),
                jni_sig!("(I)Ljava/util/List;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        let n = env
            .call_method(&found, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        let mut out = HashMap::with_capacity(n.max(0) as usize);
        for i in 0..n {
            let (package, at) = env.with_local_frame(8, |env| -> Result<(String, i64)> {
                let info = env
                    .call_method(
                        &found,
                        jni_str!("get"),
                        jni_sig!("(I)Ljava/lang/Object;"),
                        &[JValue::Int(i)],
                    )?
                    .l()?;
                let package = string_field(env, &info, jni_str!("packageName"))?;
                let at = env
                    .get_field(&info, jni_str!("firstInstallTime"), jni_sig!("J"))?
                    .j()?;
                Ok((package, at / 1000))
            })?;
            out.insert(package, at);
        }
        Ok(out)
    })
    .unwrap_or_default()
}

pub(crate) fn watched() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn runs(_: &Path, _: &str) -> bool {
    false
}

pub(crate) fn described(_: &Path) -> Option<String> {
    None
}

pub(crate) fn start(how: &Start, _: &str) -> std::io::Result<()> {
    let Start::Packaged(component) = how else {
        return Err(std::io::ErrorKind::Unsupported.into());
    };
    let (package, class) = component
        .split_once('/')
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    on_context(|env, ctx| launch(env, ctx, package, class))
}

/// The system's page about the application: storage, permissions, stop.
pub(crate) fn details(how: &Start) -> std::io::Result<()> {
    about_package(how, "android.settings.APPLICATION_DETAILS_SETTINGS")
}

/// The system asks whether to remove it; nothing is removed without that.
pub(crate) fn uninstall(how: &Start) -> std::io::Result<()> {
    about_package(how, "android.intent.action.DELETE")
}

fn about_package(how: &Start, action: &str) -> std::io::Result<()> {
    let Start::Packaged(component) = how else {
        return Err(std::io::ErrorKind::Unsupported.into());
    };
    let package = component
        .split_once('/')
        .map_or(component.as_str(), |(p, _)| p);
    on_context(|env, ctx| {
        let text = env.new_string(format!("package:{package}"))?;
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&text)],
            )?
            .l()?;
        let action = env.new_string(action)?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(NEW_TASK)],
        )?;
        start_activity(env, ctx, &intent)
    })
}

/// Runs `f` on this thread attached to the VM, with the app's context. A Java
/// exception is cleared and returned as an error.
fn on_context<T>(f: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> std::io::Result<T> {
    let ctx = ndk_context::android_context();
    if ctx.vm().is_null() || ctx.context().is_null() {
        return Err(std::io::ErrorKind::NotConnected.into());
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
    .map_err(|e: Error| std::io::Error::other(e.to_string()))
}

fn list(env: &mut Env, ctx: &JObject) -> Result<Vec<App>> {
    let pm = env
        .call_method(
            ctx,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?
        .l()?;
    let own = package_of(env, ctx)?;
    let icons = icon_dir(env, ctx)?;
    let intent = launcher_intent(env)?;
    let found = env
        .call_method(
            &pm,
            jni_str!("queryIntentActivities"),
            jni_sig!("(Landroid/content/Intent;I)Ljava/util/List;"),
            &[JValue::Object(&intent), JValue::Int(0)],
        )?
        .l()?;
    let n = env
        .call_method(&found, jni_str!("size"), jni_sig!("()I"), &[])?
        .i()?;
    let mut apps = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let app = env.with_local_frame(24, |env| one(env, ctx, &pm, &found, i, &icons))?;
        if app.path.as_os_str() != own.as_str() {
            apps.push(app);
        }
    }
    Ok(apps)
}

fn one(
    env: &mut Env,
    ctx: &JObject,
    pm: &JObject,
    found: &JObject,
    i: i32,
    icons: &Path,
) -> Result<App> {
    let info = env
        .call_method(
            found,
            jni_str!("get"),
            jni_sig!("(I)Ljava/lang/Object;"),
            &[JValue::Int(i)],
        )?
        .l()?;
    let label = env
        .call_method(
            &info,
            jni_str!("loadLabel"),
            jni_sig!("(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;"),
            &[JValue::Object(pm)],
        )?
        .l()?;
    let name = text(env, &label)?;
    let activity = env
        .get_field(
            &info,
            jni_str!("activityInfo"),
            jni_sig!("Landroid/content/pm/ActivityInfo;"),
        )?
        .l()?;
    let package = string_field(env, &activity, jni_str!("packageName"))?;
    let class = string_field(env, &activity, jni_str!("name"))?;
    let generic = category(env, ctx, &activity)?;
    let id = format!("{package}/{class}");
    let icon = icon(env, pm, &info, &icons.join(file_name(&id))).unwrap_or_default();
    Ok(App {
        also: vec![package.clone()],
        name,
        generic,
        icon,
        from: From::Installed,
        path: PathBuf::from(package),
        actions: Vec::new(),
        start: Start::Packaged(id.clone()),
        id,
    })
}

/// Android's own word for what it is, "Productivity"; empty when the
/// application declares none, as many do.
fn category(env: &mut Env, ctx: &JObject, activity: &JObject) -> Result<String> {
    let app = env
        .get_field(
            activity,
            jni_str!("applicationInfo"),
            jni_sig!("Landroid/content/pm/ApplicationInfo;"),
        )?
        .l()?;
    let category = env
        .get_field(&app, jni_str!("category"), jni_sig!("I"))?
        .i()?;
    if category < 0 {
        return Ok(String::new());
    }
    let title = env
        .call_static_method(
            jni_str!("android/content/pm/ApplicationInfo"),
            jni_str!("getCategoryTitle"),
            jni_sig!("(Landroid/content/Context;I)Ljava/lang/CharSequence;"),
            &[JValue::Object(ctx), JValue::Int(category)],
        )?
        .l()?;
    if title.is_null() {
        Ok(String::new())
    } else {
        text(env, &title)
    }
}

/// The icon drawn once into a PNG beside the others; a file already there is
/// kept, so a reading after the first draws only what was installed since.
fn icon(env: &mut Env, pm: &JObject, info: &JObject, file: &Path) -> Result<String> {
    let path = file.to_string_lossy().into_owned();
    if file.exists() {
        return Ok(path);
    }
    let drawable = env
        .call_method(
            info,
            jni_str!("loadIcon"),
            jni_sig!("(Landroid/content/pm/PackageManager;)Landroid/graphics/drawable/Drawable;"),
            &[JValue::Object(pm)],
        )?
        .l()?;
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
                JValue::Int(ICON),
                JValue::Int(ICON),
                JValue::Object(&config),
            ],
        )?
        .l()?;
    let canvas = env.new_object(
        jni_str!("android/graphics/Canvas"),
        jni_sig!("(Landroid/graphics/Bitmap;)V"),
        &[JValue::Object(&bitmap)],
    )?;
    let bounds = [
        JValue::Int(0),
        JValue::Int(0),
        JValue::Int(ICON),
        JValue::Int(ICON),
    ];
    env.call_method(
        &drawable,
        jni_str!("setBounds"),
        jni_sig!("(IIII)V"),
        &bounds,
    )?;
    env.call_method(
        &drawable,
        jni_str!("draw"),
        jni_sig!("(Landroid/graphics/Canvas;)V"),
        &[JValue::Object(&canvas)],
    )?;
    let png = env
        .get_static_field(
            jni_str!("android/graphics/Bitmap$CompressFormat"),
            jni_str!("PNG"),
            jni_sig!("Landroid/graphics/Bitmap$CompressFormat;"),
        )?
        .l()?;
    let part = env.new_string(format!("{path}.part"))?;
    let out = env.new_object(
        jni_str!("java/io/FileOutputStream"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(&part)],
    )?;
    env.call_method(
        &bitmap,
        jni_str!("compress"),
        jni_sig!("(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z"),
        &[JValue::Object(&png), JValue::Int(100), JValue::Object(&out)],
    )?;
    env.call_method(&out, jni_str!("close"), jni_sig!("()V"), &[])?;
    env.call_method(&bitmap, jni_str!("recycle"), jni_sig!("()V"), &[])?;
    std::fs::rename(format!("{path}.part"), file).map_err(|e| Error::ParseFailed(e.to_string()))?;
    Ok(path)
}

fn launch(env: &mut Env, ctx: &JObject, package: &str, class: &str) -> Result<()> {
    let intent = launcher_intent(env)?;
    let (package, class) = (env.new_string(package)?, env.new_string(class)?);
    env.call_method(
        &intent,
        jni_str!("setClassName"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
        &[JValue::Object(&package), JValue::Object(&class)],
    )?;
    let flags = [JValue::Int(NEW_TASK | RESET_TASK_IF_NEEDED)];
    env.call_method(
        &intent,
        jni_str!("addFlags"),
        jni_sig!("(I)Landroid/content/Intent;"),
        &flags,
    )?;
    start_activity(env, ctx, &intent)
}

fn start_activity(env: &mut Env, ctx: &JObject, intent: &JObject) -> Result<()> {
    env.call_method(
        ctx,
        jni_str!("startActivity"),
        jni_sig!("(Landroid/content/Intent;)V"),
        &[JValue::Object(intent)],
    )?;
    Ok(())
}

fn launcher_intent<'local>(env: &mut Env<'local>) -> Result<JObject<'local>> {
    let main = env.new_string("android.intent.action.MAIN")?;
    let intent = env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(&main)],
    )?;
    let launcher = env.new_string("android.intent.category.LAUNCHER")?;
    env.call_method(
        &intent,
        jni_str!("addCategory"),
        jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
        &[JValue::Object(&launcher)],
    )?;
    Ok(intent)
}

fn package_of(env: &mut Env, ctx: &JObject) -> Result<String> {
    let name = env
        .call_method(
            ctx,
            jni_str!("getPackageName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    text(env, &name)
}

/// The cache folder's `app-icons`, made when missing.
fn icon_dir(env: &mut Env, ctx: &JObject) -> Result<PathBuf> {
    let dir = env
        .call_method(
            ctx,
            jni_str!("getCacheDir"),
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
    let dir = PathBuf::from(text(env, &path)?).join("app-icons");
    std::fs::create_dir_all(&dir).map_err(|e| Error::ParseFailed(e.to_string()))?;
    Ok(dir)
}

fn string_field(env: &mut Env, obj: &JObject, name: &jni::strings::JNIStr) -> Result<String> {
    let value = env
        .get_field(obj, name, jni_sig!("Ljava/lang/String;"))?
        .l()?;
    text(env, &value)
}

/// Any `CharSequence` as a Rust string, through its `toString`.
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

/// A component as a file name: `/` and `$` are not wanted in one.
pub(crate) fn file_name(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.png")
}
