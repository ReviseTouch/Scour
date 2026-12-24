//! The call log, read and never written: the calls of the last days, so
//! the missed ones still waiting can be told apart (`Call`). The permission
//! is asked by the system's own window, on the person's choice; the phone
//! app's missed-call notifications are counted by the listener instead
//! (`bells.rs`), with none.

use super::contacts::{
    launch, long, may_ask_again, on_activity, permitted, query, request, rows, string,
};
use super::on_context;
use crate::Call;
use jni::{JValue, jni_sig, jni_str};
use std::io;

const READ: &str = "android.permission.READ_CALL_LOG";
/// `CallLog.Calls.CONTENT_URI`, and the type its list is opened by.
const CALLS: &str = "content://call_log/calls";
const LIST: &str = "vnd.android.cursor.dir/calls";

/// Whether the person let the app read the call log.
pub fn calls_allowed() -> bool {
    permitted(READ)
}

/// The system's window asking to read the call log.
pub fn ask_calls() -> io::Result<()> {
    request(READ)
}

/// As [`super::may_ask_contacts_again`], for the call log.
pub fn may_ask_calls_again() -> bool {
    may_ask_again(READ)
}

/// The calls since `since`, milliseconds since 1970, in the log's order.
pub fn calls(since: i64) -> io::Result<Vec<Call>> {
    on_context(|env, ctx| {
        let resolver = env
            .call_method(
                ctx,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let since = since.to_string();
        let cursor = query(
            env,
            &resolver,
            CALLS,
            &[
                "number",
                // `Calls.CACHED_NAME`, whose column is `name`: `cached_name`
                // throws (7 December, every phone).
                "name",
                "date",
                "type",
                "new",
                "presentation",
            ],
            "date>=?",
            &[since.as_str()],
        )?;
        let mut out = Vec::new();
        rows(env, &cursor, |env, c| {
            out.push(Call {
                number: string(env, c, 0)?,
                name: string(env, c, 1)?,
                at: long(env, c, 2)?,
                kind: u32::try_from(long(env, c, 3)?).unwrap_or(0),
                new: long(env, c, 4)? != 0,
                shown: long(env, c, 5)? == 1,
            });
            Ok(())
        })?;
        Ok(out)
    })
}

/// The phone app's list of calls; its dialler when it has no such page.
pub fn open_calls() -> io::Result<()> {
    on_activity(|env, activity| {
        let text = env.new_string(CALLS)?;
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
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        let kind = env.new_string(LIST)?;
        env.call_method(
            &intent,
            jni_str!("setDataAndType"),
            jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&uri), JValue::Object(&kind)],
        )?;
        if launch(env, activity, &intent).is_ok() {
            return Ok(());
        }
        let action = env.new_string("android.intent.action.DIAL")?;
        let dialler = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        launch(env, activity, &dialler)
    })
}
