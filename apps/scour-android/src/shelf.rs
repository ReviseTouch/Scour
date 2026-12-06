//! Scour as a place in the system's file chooser: `Shelf`, the Java
//! `DocumentsProvider` beside the activities, asks here for the files a query
//! finds (docs/ANDROID.md §12). It runs in a process of its own, where no
//! activity's glue tells the library the application: [`adopt`] does, once.

use jni::objects::{JClass, JObject, JString};
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Rows the chooser is given: more than the phone's face shows, as the
/// chooser scrolls and sorts them itself.
const ROWS: u32 = 200;

/// How long a search waits for the service, which this process may have
/// just started: an index opened cold takes a second or two.
const PATIENCE: Duration = Duration::from_secs(8);

/// `Shelf.ask`: the paths of the files `query` finds, a line each, the
/// newest first; `types` are the MIME types asked for, a line each. Null when
/// the service did not answer.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_revisetouch_scour_Shelf_ask<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
    query: JString<'caller>,
    types: JString<'caller>,
) -> JString<'caller> {
    unowned
        .with_env(|env| -> jni::errors::Result<JString<'caller>> {
            adopt(env, &context)?;
            let query = query.try_to_string(env)?;
            let types = types.try_to_string(env)?;
            match found(&query, &types) {
                Some(paths) => JString::from_str(env, paths.join("\n")),
                None => Ok(JString::null()),
            }
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// The library told the application, and its output sent to the system
/// log, the first time: what `android_main` does for the activities.
fn adopt(env: &mut Env, context: &JObject) -> jni::errors::Result<()> {
    static ADOPTED: OnceLock<()> = OnceLock::new();
    if ADOPTED.get().is_some() {
        return Ok(());
    }
    let app = env
        .call_method(
            context,
            jni_str!("getApplicationContext"),
            jni_sig!("()Landroid/content/Context;"),
            &[],
        )?
        .l()?;
    let app = env.new_global_ref(app)?;
    let vm = env.get_java_vm()?;
    ADOPTED.get_or_init(|| {
        crate::to_logcat();
        // SAFETY: once in this process, which no activity's glue runs in to
        // have set it; the global reference is kept for the process's life.
        unsafe {
            ndk_context::initialize_android_context(vm.get_raw().cast(), app.into_raw().cast());
        }
        // As `android_main`: the app's own folder stands in for a home.
        // SAFETY: before any thread of Scour's starts in this process.
        unsafe { std::env::set_var("HOME", scour_device::home()) };
        crate::service::start();
    });
    Ok(())
}

/// The top, nothing typed: files, and nothing hidden — a `.nomedia`, a
/// thumbnail cache — as a folder's listing leaves them out.
const NEWEST: &str = "file: !/.";

/// The query as Scour reads it, the types asked for put in front, and the
/// paths it finds; the newest files when nothing is typed. Lines are the
/// separator, so a name with one in it is not offered.
fn found(query: &str, types: &str) -> Option<Vec<String>> {
    let types: Vec<String> = types
        .lines()
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let filter = crate::pick::filter(&types, scour_device::extension_of);
    let typed = query.trim();
    let query = match (filter, typed.is_empty()) {
        (Some(f), true) => format!("{NEWEST} {f}"),
        (Some(f), false) => format!("{f} {typed}"),
        (None, true) => NEWEST.to_owned(),
        (None, false) => typed.to_owned(),
    };
    let until = Instant::now() + PATIENCE;
    loop {
        let answer = crate::found::search_up_to(query.clone(), "", ROWS);
        if answer.answered {
            return Some(
                answer
                    .hits
                    .into_iter()
                    .map(|h| h.path)
                    .filter(|p| !p.contains('\n'))
                    .collect(),
            );
        }
        if Instant::now() > until {
            eprintln!("scour: the chooser asked, and no service answered");
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
