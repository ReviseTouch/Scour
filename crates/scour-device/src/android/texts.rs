//! The messages not yet read, from the phone's own store of them: who sent
//! each and when, never its words (`Text`). Read only. The permission is
//! asked by the system's own window, on the person's choice; the messaging
//! app's notifications are counted by the listener instead (`bells.rs`),
//! with none.

use super::contacts::{
    launch, long, may_ask_again, on_activity, permitted, query, request, rows, string,
};
use super::on_context;
use crate::Text;
use jni::{JValue, jni_sig, jni_str};
use std::io;

const READ: &str = "android.permission.READ_SMS";
/// `Telephony.Sms.Inbox.CONTENT_URI`.
const INBOX: &str = "content://sms/inbox";

/// Whether the person let the app see who wrote.
pub fn texts_allowed() -> bool {
    permitted(READ)
}

/// The system's window asking to read the messages' senders.
pub fn ask_texts() -> io::Result<()> {
    request(READ)
}

/// As [`super::may_ask_contacts_again`], for the messages.
pub fn may_ask_texts_again() -> bool {
    may_ask_again(READ)
}

/// The messages received since `since`, milliseconds since 1970, and not
/// yet read: their sender and time alone.
pub fn unread_texts(since: i64) -> io::Result<Vec<Text>> {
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
            INBOX,
            &["address", "date"],
            "read=0 AND date>=?",
            &[since.as_str()],
        )?;
        let mut out = Vec::new();
        rows(env, &cursor, |env, c| {
            out.push(Text {
                from: string(env, c, 0)?,
                at: long(env, c, 1)?,
            });
            Ok(())
        })?;
        Ok(out)
    })
}

/// The messaging app the person chose, at its own first page.
pub fn open_texts() -> io::Result<()> {
    on_activity(|env, activity| {
        let action = env.new_string("android.intent.action.MAIN")?;
        let category = env.new_string("android.intent.category.APP_MESSAGING")?;
        let intent = env
            .call_static_method(
                jni_str!("android/content/Intent"),
                jni_str!("makeMainSelectorActivity"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&action), JValue::Object(&category)],
            )?
            .l()?;
        launch(env, activity, &intent)
    })
}
