//! Android: the launcher's list from `PackageManager`, each started by its
//! component. The JVM and the context come from `ndk-context`, which the
//! activity's glue fills; the manifest's `<queries>` makes the list visible.

use crate::names::{Named, read_names, write_names};
use crate::{Action, App, From, Start};
use jni::errors::{Error, Result};
use jni::objects::{JObject, JString};
use jni::{Env, JValue, JavaVM, jni_sig, jni_str};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Pixels of a cached icon's side: 48 dp at the densest screens.
const ICON: i32 = 144;
const NEW_TASK: i32 = 0x1000_0000;
const RESET_TASK_IF_NEEDED: i32 = 0x0020_0000;
/// An action's start that is a shortcut: this, its package, a line feed, its
/// id. A component never begins so.
const SHORTCUT: &str = "shortcut:";
/// `ShortcutQuery`: the dynamic and the manifest's, not those pinned to a
/// home screen.
const MATCH_DYNAMIC: i32 = 1;
const MATCH_MANIFEST: i32 = 8;
/// The most shortcuts offered, as launchers do.
const MOST_SHORTCUTS: usize = 6;
const GET_META_DATA: i32 = 0x80;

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
    if let Some(rest) = component.strip_prefix(SHORTCUT) {
        let (package, id) = rest
            .split_once('\n')
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        return on_context(|env, ctx| {
            let apps = launcher_apps(env, ctx)?;
            let (package, id) = (env.new_string(package)?, env.new_string(id)?);
            let user = my_user(env)?;
            let none = JObject::null();
            env.call_method(
                &apps,
                jni_str!("startShortcut"),
                jni_sig!(
                    "(Ljava/lang/String;Ljava/lang/String;Landroid/graphics/Rect;Landroid/os/Bundle;Landroid/os/UserHandle;)V"
                ),
                &[
                    JValue::Object(&package),
                    JValue::Object(&id),
                    JValue::Object(&none),
                    JValue::Object(&none),
                    JValue::Object(&user),
                ],
            )?;
            Ok(())
        });
    }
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

/// The application's own shortcuts — "New message", "Scan" — as actions,
/// the manifest's first, each by its rank. `None` while Scour may not read
/// them: Android gives them to the home app alone.
pub(crate) fn shortcuts(how: &Start) -> Option<Vec<Action>> {
    let Start::Packaged(component) = how else {
        return Some(Vec::new());
    };
    let package = component.split_once('/')?.0.to_owned();
    on_context(|env, ctx| {
        let apps = launcher_apps(env, ctx)?;
        let host = env
            .call_method(&apps, jni_str!("hasShortcutHostPermission"), jni_sig!("()Z"), &[])?
            .z()?;
        if !host {
            return Ok(None);
        }
        let query = env.new_object(
            jni_str!("android/content/pm/LauncherApps$ShortcutQuery"),
            jni_sig!("()V"),
            &[],
        )?;
        let name = env.new_string(&package)?;
        env.call_method(
            &query,
            jni_str!("setPackage"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/pm/LauncherApps$ShortcutQuery;"),
            &[JValue::Object(&name)],
        )?;
        env.call_method(
            &query,
            jni_str!("setQueryFlags"),
            jni_sig!("(I)Landroid/content/pm/LauncherApps$ShortcutQuery;"),
            &[JValue::Int(MATCH_DYNAMIC | MATCH_MANIFEST)],
        )?;
        let user = my_user(env)?;
        let list = env
            .call_method(
                &apps,
                jni_str!("getShortcuts"),
                jni_sig!(
                    "(Landroid/content/pm/LauncherApps$ShortcutQuery;Landroid/os/UserHandle;)Ljava/util/List;"
                ),
                &[JValue::Object(&query), JValue::Object(&user)],
            )?
            .l()?;
        if list.is_null() {
            return Ok(Some(Vec::new()));
        }
        let n = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        let mut found: Vec<(bool, i32, String, String)> = Vec::new();
        for i in 0..n {
            let one = env.with_local_frame(8, |env| -> Result<Option<(bool, i32, String, String)>> {
                let info = env
                    .call_method(
                        &list,
                        jni_str!("get"),
                        jni_sig!("(I)Ljava/lang/Object;"),
                        &[JValue::Int(i)],
                    )?
                    .l()?;
                let on = env
                    .call_method(&info, jni_str!("isEnabled"), jni_sig!("()Z"), &[])?
                    .z()?;
                let label = env
                    .call_method(
                        &info,
                        jni_str!("getShortLabel"),
                        jni_sig!("()Ljava/lang/CharSequence;"),
                        &[],
                    )?
                    .l()?;
                if !on || label.is_null() {
                    return Ok(None);
                }
                let label = text(env, &label)?;
                let id = env
                    .call_method(&info, jni_str!("getId"), jni_sig!("()Ljava/lang/String;"), &[])?
                    .l()?;
                let id = text(env, &id)?;
                let manifest = env
                    .call_method(&info, jni_str!("isDeclaredInManifest"), jni_sig!("()Z"), &[])?
                    .z()?;
                let rank = env
                    .call_method(&info, jni_str!("getRank"), jni_sig!("()I"), &[])?
                    .i()?;
                Ok(Some((!manifest, rank, label, id)))
            })?;
            found.extend(one);
        }
        found.sort();
        Ok(Some(
            found
                .into_iter()
                .take(MOST_SHORTCUTS)
                .map(|(_, _, name, id)| Action {
                    name,
                    start: Start::Packaged(format!("{SHORTCUT}{package}\n{id}")),
                })
                .collect(),
        ))
    })
    .ok()
    .flatten()
}

/// Whether the application's manifest declares shortcuts: known without
/// being the home app, so the sheet can say they wait for it.
pub(crate) fn declares_shortcuts(how: &Start) -> bool {
    let Start::Packaged(component) = how else {
        return false;
    };
    let Some((package, class)) = component.split_once('/') else {
        return false;
    };
    on_context(|env, ctx| {
        let pm = env
            .call_method(
                ctx,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let (package, class) = (env.new_string(package)?, env.new_string(class)?);
        let name = env.new_object(
            jni_str!("android/content/ComponentName"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&package), JValue::Object(&class)],
        )?;
        let info = env
            .call_method(
                &pm,
                jni_str!("getActivityInfo"),
                jni_sig!("(Landroid/content/ComponentName;I)Landroid/content/pm/ActivityInfo;"),
                &[JValue::Object(&name), JValue::Int(GET_META_DATA)],
            )?
            .l()?;
        let meta = env
            .get_field(&info, jni_str!("metaData"), jni_sig!("Landroid/os/Bundle;"))?
            .l()?;
        if meta.is_null() {
            return Ok(false);
        }
        let key = env.new_string("android.app.shortcuts")?;
        env.call_method(
            &meta,
            jni_str!("containsKey"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::Object(&key)],
        )?
        .z()
    })
    .unwrap_or(false)
}

fn launcher_apps<'l>(env: &mut Env<'l>, ctx: &JObject) -> Result<JObject<'l>> {
    let name = env.new_string("launcherapps")?;
    env.call_method(
        ctx,
        jni_str!("getSystemService"),
        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[JValue::Object(&name)],
    )?
    .l()
}

fn my_user<'l>(env: &mut Env<'l>) -> Result<JObject<'l>> {
    env.call_static_method(
        jni_str!("android/os/Process"),
        jni_str!("myUserHandle"),
        jni_sig!("()Landroid/os/UserHandle;"),
        &[],
    )?
    .l()
}

/// The activities that answer an intent — `action`, with `data` and
/// `category` when not empty — as `package/class`: which apps dial, browse
/// or keep the time. Empty when the system cannot be asked.
pub(crate) fn answering(action: &str, data: &str, category: &str) -> Vec<String> {
    on_context(|env, ctx| {
        let pm = env
            .call_method(
                ctx,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let action = env.new_string(action)?;
        let intent = if data.is_empty() {
            env.new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&action)],
            )?
        } else {
            let text = env.new_string(data)?;
            let uri = env
                .call_static_method(
                    jni_str!("android/net/Uri"),
                    jni_str!("parse"),
                    jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                    &[JValue::Object(&text)],
                )?
                .l()?;
            env.new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
                &[JValue::Object(&action), JValue::Object(&uri)],
            )?
        };
        if !category.is_empty() {
            let category = env.new_string(category)?;
            env.call_method(
                &intent,
                jni_str!("addCategory"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&category)],
            )?;
        }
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
        let mut ids = Vec::new();
        for i in 0..n {
            let id = env.with_local_frame(8, |env| -> Result<String> {
                let info = env
                    .call_method(
                        &found,
                        jni_str!("get"),
                        jni_sig!("(I)Ljava/lang/Object;"),
                        &[JValue::Int(i)],
                    )?
                    .l()?;
                let activity = env
                    .get_field(
                        &info,
                        jni_str!("activityInfo"),
                        jni_sig!("Landroid/content/pm/ActivityInfo;"),
                    )?
                    .l()?;
                let package = string_field(env, &activity, jni_str!("packageName"))?;
                let class = string_field(env, &activity, jni_str!("name"))?;
                Ok(format!("{package}/{class}"))
            })?;
            ids.push(id);
        }
        Ok(ids)
    })
    .unwrap_or_default()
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
    let names_file = icons.with_file_name("app-names");
    let stamp = names_stamp(env)?;
    let had = read_names(&names_file, &stamp);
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
    let mut names = HashMap::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let (app, source) =
            env.with_local_frame(24, |env| one(env, ctx, &pm, &found, i, &icons, &had))?;
        names.insert(
            app.id.clone(),
            Named {
                source,
                name: app.name.clone(),
                generic: app.generic.clone(),
            },
        );
        if app.path.as_os_str() != own.as_str() {
            apps.push(app);
        }
    }
    if names != had {
        write_names(&names_file, &stamp, &names);
    }
    Ok(apps)
}

/// What the names were read in: the language and the system's build. A
/// list read in another is read again whole.
fn names_stamp(env: &mut Env) -> Result<String> {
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
    let tag = text(env, &tag)?;
    let build = env
        .get_static_field(
            jni_str!("android/os/Build"),
            jni_str!("FINGERPRINT"),
            jni_sig!("Ljava/lang/String;"),
        )?
        .l()?;
    let build = text(env, &build)?;
    Ok(format!("{tag} {build}"))
}

/// One application of the list, and the APK it is read from.
fn one(
    env: &mut Env,
    ctx: &JObject,
    pm: &JObject,
    found: &JObject,
    i: i32,
    icons: &Path,
    had: &HashMap<String, Named>,
) -> Result<(App, String)> {
    let info = env
        .call_method(
            found,
            jni_str!("get"),
            jni_sig!("(I)Ljava/lang/Object;"),
            &[JValue::Int(i)],
        )?
        .l()?;
    let activity = env
        .get_field(
            &info,
            jni_str!("activityInfo"),
            jni_sig!("Landroid/content/pm/ActivityInfo;"),
        )?
        .l()?;
    let package = string_field(env, &activity, jni_str!("packageName"))?;
    let class = string_field(env, &activity, jni_str!("name"))?;
    let id = format!("{package}/{class}");
    let app_info = env
        .get_field(
            &activity,
            jni_str!("applicationInfo"),
            jni_sig!("Landroid/content/pm/ApplicationInfo;"),
        )?
        .l()?;
    let source = env
        .get_field(
            &app_info,
            jni_str!("sourceDir"),
            jni_sig!("Ljava/lang/String;"),
        )?
        .l()?;
    let source = if source.is_null() {
        String::new()
    } else {
        text(env, &source)?
    };
    let icon_file = icons.join(file_name(&id));
    let (name, generic) = match had.get(&id) {
        Some(n) if n.source == source && !source.is_empty() => (n.name.clone(), n.generic.clone()),
        was => {
            // Updated since: its icon may be new as well.
            if was.is_some() {
                let _ = std::fs::remove_file(&icon_file);
            }
            let label = env
                .call_method(
                    &info,
                    jni_str!("loadLabel"),
                    jni_sig!("(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;"),
                    &[JValue::Object(pm)],
                )?
                .l()?;
            (text(env, &label)?, category(env, ctx, &activity)?)
        }
    };
    let icon = icon(env, pm, &info, &icon_file).unwrap_or_default();
    let app = App {
        also: vec![package.clone()],
        name,
        generic,
        icon,
        from: From::Installed,
        path: PathBuf::from(package),
        actions: Vec::new(),
        start: Start::Packaged(id.clone()),
        id,
    };
    Ok((app, source))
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
    // An icon made before adaptive ones is any shape, often a glyph meant
    // for a ground it does not bring: drawn smaller on a plain tile of the
    // system's own shape, light or dark against the glyph.
    let adaptive = env.is_instance_of(
        &drawable,
        jni_str!("android/graphics/drawable/AdaptiveIconDrawable"),
    )?;
    if !adaptive {
        let n = (ICON * ICON) as usize;
        let ints = env.new_int_array(n)?;
        env.call_method(
            &bitmap,
            jni_str!("getPixels"),
            jni_sig!("([IIIIIII)V"),
            &[
                JValue::Object(&ints),
                JValue::Int(0),
                JValue::Int(ICON),
                JValue::Int(0),
                JValue::Int(0),
                JValue::Int(ICON),
                JValue::Int(ICON),
            ],
        )?;
        let mut argb = vec![0i32; n];
        ints.get_region(env, 0, &mut argb)?;
        let clear = env
            .get_static_field(
                jni_str!("android/graphics/PorterDuff$Mode"),
                jni_str!("CLEAR"),
                jni_sig!("Landroid/graphics/PorterDuff$Mode;"),
            )?
            .l()?;
        env.call_method(
            &canvas,
            jni_str!("drawColor"),
            jni_sig!("(ILandroid/graphics/PorterDuff$Mode;)V"),
            &[JValue::Int(0), JValue::Object(&clear)],
        )?;
        let ground = env.new_object(
            jni_str!("android/graphics/drawable/ColorDrawable"),
            jni_sig!("(I)V"),
            &[JValue::Int(crate::tile(&argb) as i32)],
        )?;
        let nothing = env.new_object(
            jni_str!("android/graphics/drawable/ColorDrawable"),
            jni_sig!("(I)V"),
            &[JValue::Int(0)],
        )?;
        let tile = env.new_object(
            jni_str!("android/graphics/drawable/AdaptiveIconDrawable"),
            jni_sig!("(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V"),
            &[JValue::Object(&ground), JValue::Object(&nothing)],
        )?;
        env.call_method(&tile, jni_str!("setBounds"), jni_sig!("(IIII)V"), &bounds)?;
        env.call_method(
            &tile,
            jni_str!("draw"),
            jni_sig!("(Landroid/graphics/Canvas;)V"),
            &[JValue::Object(&canvas)],
        )?;
        let inset = ICON * 17 / 100;
        env.call_method(
            &drawable,
            jni_str!("setBounds"),
            jni_sig!("(IIII)V"),
            &[
                JValue::Int(inset),
                JValue::Int(inset),
                JValue::Int(ICON - inset),
                JValue::Int(ICON - inset),
            ],
        )?;
        env.call_method(
            &drawable,
            jni_str!("draw"),
            jni_sig!("(Landroid/graphics/Canvas;)V"),
            &[JValue::Object(&canvas)],
        )?;
    }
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
    // `app-icons` held them drawn before old icons had a tile.
    let cache = PathBuf::from(text(env, &path)?);
    let _ = std::fs::remove_dir_all(cache.join("app-icons"));
    let dir = cache.join("app-icons-2");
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
