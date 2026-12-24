//! The phone's own apps asked for a page: the clock for a timer, the
//! settings for one of theirs. Apart from the address book's reader, whose
//! Java calls a test keeps to reads.

use super::contacts::{launch, on_activity};
use jni::{JValue, jni_sig, jni_str};
use std::io;

/// A timer of `seconds` started by the clock app, which shows it running.
pub fn set_timer(seconds: u32) -> io::Result<()> {
    on_activity(|env, activity| {
        let action = env.new_string("android.intent.action.SET_TIMER")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        let length = env.new_string("android.intent.extra.alarm.LENGTH")?;
        env.call_method(
            &intent,
            jni_str!("putExtra"),
            jni_sig!("(Ljava/lang/String;I)Landroid/content/Intent;"),
            &[
                JValue::Object(&length),
                JValue::Int(i32::try_from(seconds).unwrap_or(i32::MAX)),
            ],
        )?;
        launch(env, activity, &intent)
    })
}

/// A page of the system's settings, by the action that opens it:
/// `android.settings.WIFI_SETTINGS`.
pub fn open_settings(action: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let action = env.new_string(action)?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        launch(env, activity, &intent)
    })
}
