//! How many notifications each application has waiting, as the activity's
//! listener counts them (`Bell.java`): the number on an application's icon.
//! The listener is allowed in the system's settings alone, and bound only
//! while the window shows; the library is told each time the counts change.

use super::contacts::on_activity;
use super::text;
use jni::objects::JClass;
use jni::{EnvUnowned, JValue, NativeMethod, jni_sig, jni_str};
use std::collections::HashMap;
use std::io;
use std::sync::RwLock;

type Rung = Box<dyn Fn() + Send + Sync>;
static RUNG: RwLock<Option<Rung>> = RwLock::new(None);

/// `f` called, on the activity's own thread, each time the counts change.
/// Set by each window that starts: a process may outlive one.
pub fn on_bells(f: impl Fn() + Send + Sync + 'static) {
    *RUNG.write().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(f));
    let r = on_activity(|env, activity| {
        let loader = env
            .call_method(
                activity,
                jni_str!("getClassLoader"),
                jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let name = env.new_string("io.github.revisetouch.scour.Scour")?;
        let class = env
            .call_method(
                &loader,
                jni_str!("loadClass"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let class = env.cast_local::<JClass>(class)?;
        // SAFETY: `rung` is a static method's function, of the signature
        // given: no arguments, nothing returned.
        unsafe {
            let methods = [NativeMethod::from_raw_parts(
                jni_str!("rung"),
                jni_str!("()V"),
                rung as *mut std::ffi::c_void,
            )];
            env.register_native_methods(&class, &methods)?;
        }
        env.call_method(activity, jni_str!("hear"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("scour: the notifications' counts are not listened to: {e}");
    }
}

/// `Scour.rung`, on the activity's main thread.
extern "system" fn rung<'local>(_env: EnvUnowned<'local>, _class: JClass<'local>) {
    if let Some(f) = RUNG.read().unwrap_or_else(|p| p.into_inner()).as_ref() {
        f();
    }
}

/// Each application's count, by its package; none while the listener is
/// not bound.
pub fn bells() -> HashMap<String, u32> {
    let text = on_activity(|env, activity| {
        let counts = env
            .call_method(
                activity,
                jni_str!("bells"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if counts.is_null() {
            return Ok(String::new());
        }
        text(env, &counts)
    })
    .unwrap_or_default();
    crate::bells_from(&text)
}

/// How many calls the phone app's notifications say were missed and are
/// still waiting; none while the listener is not bound.
pub fn missed_waiting() -> u32 {
    on_activity(|env, activity| {
        env.call_method(activity, jni_str!("missed"), jni_sig!("()I"), &[])?
            .i()
    })
    .map_or(0, |n| u32::try_from(n).unwrap_or(0))
}

/// How many messages the messaging app's notifications say wait to be
/// read; none while the listener is not bound.
pub fn texts_waiting() -> u32 {
    on_activity(|env, activity| {
        env.call_method(activity, jni_str!("texts"), jni_sig!("()I"), &[])?
            .i()
    })
    .map_or(0, |n| u32::try_from(n).unwrap_or(0))
}

/// Whether the person has allowed the listener in the system's settings.
pub fn bells_allowed() -> bool {
    on_activity(|env, activity| {
        env.call_method(activity, jni_str!("bellsAllowed"), jni_sig!("()Z"), &[])?
            .z()
    })
    .unwrap_or(false)
}

/// The setting changed: the activity reads it again, and binds the listener
/// or lets it go.
pub fn want_bells() {
    let _ = on_activity(|env, activity| {
        env.call_method(activity, jni_str!("bellsWanted"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// The system's page where the listener is allowed.
pub fn ask_bells() -> io::Result<()> {
    on_activity(|env, activity| {
        env.call_method(activity, jni_str!("askBells"), jni_sig!("()V"), &[])?;
        Ok(())
    })
}
