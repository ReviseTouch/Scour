//! The address book, read and never written: every person with their
//! numbers, addresses and companies, and the accounts that hold them. The
//! permission is asked by the system's own window, on the person's tap.

use super::{activity, intent_with_uri, on_context, start, strings, text};
use crate::{Account, Authenticator, Contact, NumberKind};
use jni::errors::Result;
use jni::objects::{JObject, JObjectArray, JThrowable};
use jni::{Env, JValue, jni_sig, jni_str};
use std::collections::HashMap;
use std::io;

const READ: &str = "android.permission.READ_CONTACTS";
/// `ContactsContract.Data` and `RawContacts`, read through the resolver.
const DATA: &str = "content://com.android.contacts/data";
const RAW: &str = "content://com.android.contacts/raw_contacts";
/// The kinds of row read: a name alone keeps a person with nothing else.
const NAME: &str = "vnd.android.cursor.item/name";
const PHONE: &str = "vnd.android.cursor.item/phone_v2";
const EMAIL: &str = "vnd.android.cursor.item/email_v2";
const COMPANY: &str = "vnd.android.cursor.item/organization";
/// The request's number; nothing waits on its answer, which is read again
/// from `checkSelfPermission`.
const ASKED: i32 = 7;

/// Whether the person let the app read contacts.
pub fn contacts_allowed() -> bool {
    permitted(READ)
}

/// The system's window asking to read contacts. Once refused for good it
/// answers at once without showing: [`may_ask_contacts_again`] says so.
pub fn ask_contacts() -> io::Result<()> {
    request(READ)
}

/// True after one refusal, false before any and after the second, when
/// only the app's page in the settings can give it.
pub fn may_ask_contacts_again() -> bool {
    may_ask_again(READ)
}

/// Whether the app holds `permission`.
pub(super) fn permitted(permission: &str) -> bool {
    on_context(|env, ctx| {
        let p = env.new_string(permission)?;
        Ok(env
            .call_method(
                ctx,
                jni_str!("checkSelfPermission"),
                jni_sig!("(Ljava/lang/String;)I"),
                &[JValue::Object(&p)],
            )?
            .i()?
            == 0)
    })
    .unwrap_or(false)
}

/// The system's window asking for `permission`.
pub(super) fn request(permission: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let wanted = strings(env, [permission.to_owned()])?;
        env.call_method(
            activity,
            jni_str!("requestPermissions"),
            jni_sig!("([Ljava/lang/String;I)V"),
            &[JValue::Object(&wanted), JValue::Int(ASKED)],
        )?;
        Ok(())
    })
}

/// Whether the system would show its window for `permission` again.
pub(super) fn may_ask_again(permission: &str) -> bool {
    on_activity(|env, activity| {
        let p = env.new_string(permission)?;
        env.call_method(
            activity,
            jni_str!("shouldShowRequestPermissionRationale"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::Object(&p)],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// The app's own page in the system's settings, where its permissions are.
pub fn app_settings() -> io::Result<()> {
    on_activity(|env, activity| {
        let package = env
            .call_method(
                activity,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let package = text(env, &package)?;
        let intent = intent_with_uri(
            env,
            "android.settings.APPLICATION_DETAILS_SETTINGS",
            &format!("package:{package}"),
        )?;
        launch(env, activity, &intent)
    })
}

/// Everyone in the address book, joined as the contacts app joins them,
/// by name. Two queries: the raw contacts for their accounts, then their
/// rows of the four kinds.
pub fn contacts() -> io::Result<Vec<Contact>> {
    on_context(|env, ctx| {
        let resolver = env
            .call_method(
                ctx,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let mut accounts: HashMap<i64, Account> = HashMap::new();
        let raw = query(
            env,
            &resolver,
            RAW,
            &["_id", "account_type", "account_name"],
            "deleted=0",
            &[],
        )?;
        rows(env, &raw, |env, c| {
            let id = long(env, c, 0)?;
            let kind = string(env, c, 1)?;
            let name = string(env, c, 2)?;
            accounts.insert(id, Account { kind, name });
            Ok(())
        })?;
        let data = query(
            env,
            &resolver,
            DATA,
            &[
                "contact_id",
                "raw_contact_id",
                "mimetype",
                "data1",
                "display_name",
                "lookup",
                "starred",
                "data2",
                "data3",
                "is_primary",
                "is_super_primary",
            ],
            "mimetype IN (?,?,?,?)",
            &[NAME, PHONE, EMAIL, COMPANY],
        )?;
        let mut people: Vec<Contact> = Vec::new();
        let mut at: HashMap<i64, usize> = HashMap::new();
        // The people whose default number is the whole contact's: a part's
        // own default does not take its place.
        let mut whole: Vec<bool> = Vec::new();
        rows(env, &data, |env, c| {
            let id = long(env, c, 0)?;
            let raw = long(env, c, 1)?;
            let i = match at.get(&id) {
                Some(&i) => i,
                None => {
                    people.push(Contact {
                        id,
                        lookup: string(env, c, 5)?,
                        name: string(env, c, 4)?,
                        starred: long(env, c, 6)? != 0,
                        ..Contact::default()
                    });
                    at.insert(id, people.len() - 1);
                    whole.push(false);
                    people.len() - 1
                }
            };
            let p = &mut people[i];
            if let Some(a) = accounts.get(&raw)
                && !p.accounts.contains(a)
            {
                p.accounts.push(a.clone());
            }
            let kind = string(env, c, 2)?;
            let value = string(env, c, 3)?.trim().to_owned();
            if kind == PHONE && !value.is_empty() {
                let k = match p.phones.iter().position(|n| *n == value) {
                    Some(k) => k,
                    None => {
                        p.phones.push(value);
                        p.phone_kinds.push(NumberKind {
                            kind: u32::try_from(long(env, c, 7)?).unwrap_or(0),
                            label: string(env, c, 8)?,
                        });
                        p.phones.len() - 1
                    }
                };
                if long(env, c, 10)? != 0 {
                    p.primary = Some(k);
                    whole[i] = true;
                } else if long(env, c, 9)? != 0 && !whole[i] && p.primary.is_none() {
                    p.primary = Some(k);
                }
                return Ok(());
            }
            let list = match kind.as_str() {
                EMAIL => &mut p.emails,
                COMPANY => &mut p.companies,
                _ => return Ok(()),
            };
            if !value.is_empty() && !list.contains(&value) {
                list.push(value);
            }
            Ok(())
        })?;
        people.retain(|p| !p.name.trim().is_empty());
        Ok(people)
    })
}

/// The account types the phone knows and their names, as the apps that
/// add them name them. One the app may not see has no label here.
pub fn authenticators() -> Vec<Authenticator> {
    on_context(|env, ctx| {
        let manager = env
            .call_static_method(
                jni_str!("android/accounts/AccountManager"),
                jni_str!("get"),
                jni_sig!("(Landroid/content/Context;)Landroid/accounts/AccountManager;"),
                &[JValue::Object(ctx)],
            )?
            .l()?;
        let types = env
            .call_method(
                &manager,
                jni_str!("getAuthenticatorTypes"),
                jni_sig!("()[Landroid/accounts/AuthenticatorDescription;"),
                &[],
            )?
            .l()?;
        let types = env.cast_local::<JObjectArray>(types)?;
        let pm = env
            .call_method(
                ctx,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let n = types.len(env)?;
        let mut out = Vec::new();
        for i in 0..n {
            let one = env.with_local_frame(16, |env| -> Result<Option<Authenticator>> {
                let d = types.get_element(env, i)?;
                let kind = field(env, &d, jni_str!("type"))?;
                let package = field(env, &d, jni_str!("packageName"))?;
                let id = env
                    .get_field(&d, jni_str!("labelId"), jni_sig!("I"))?
                    .i()?;
                if kind.is_empty() || id == 0 {
                    return Ok(None);
                }
                let name = env.new_string(&package)?;
                let none = JObject::null();
                let label = env.call_method(
                    &pm,
                    jni_str!("getText"),
                    jni_sig!("(Ljava/lang/String;ILandroid/content/pm/ApplicationInfo;)Ljava/lang/CharSequence;"),
                    &[JValue::Object(&name), JValue::Int(id), JValue::Object(&none)],
                );
                // A package hidden from the app throws; it is only unnamed.
                if env.exception_check() {
                    env.exception_clear();
                    return Ok(None);
                }
                let label = label?.l()?;
                if label.is_null() {
                    return Ok(None);
                }
                Ok(Some(Authenticator {
                    kind,
                    label: text(env, &label)?,
                    package,
                }))
            })?;
            out.extend(one);
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// The dialler with the number in it; the call is the person's to make.
pub fn dial(number: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let intent = intent_with_uri(
            env,
            "android.intent.action.DIAL",
            &format!("tel:{}", encoded(number)),
        )?;
        launch(env, activity, &intent)
    })
}

/// A message or a mail begun: `smsto:` and `mailto:` addresses.
pub fn send_to(address: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let intent = intent_with_uri(env, "android.intent.action.SENDTO", address)?;
        launch(env, activity, &intent)
    })
}

/// A message begun in that one app and no other: WhatsApp answers an
/// `smsto:` number with its chat, and nothing reaches a browser.
pub fn send_to_in(address: &str, package: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let intent = intent_with_uri(env, "android.intent.action.SENDTO", address)?;
        let package = env.new_string(package)?;
        env.call_method(
            &intent,
            jni_str!("setPackage"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&package)],
        )?;
        launch(env, activity, &intent)
    })
}

/// The person in the phone's contacts app.
pub fn open_contact(id: i64, lookup: &str) -> io::Result<()> {
    on_activity(|env, activity| {
        let address = format!(
            "content://com.android.contacts/contacts/lookup/{}/{id}",
            encoded(lookup)
        );
        let intent = intent_with_uri(env, "android.intent.action.VIEW", &address)?;
        launch(env, activity, &intent)
    })
}

/// Everything but letters, digits and `+` written as `%XX`, for an address.
fn encoded(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'+' || b == b'.' || b == b'-' || b == b'_' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Another app's page started over this one, so Back comes here. From the
/// activity: the glue's application context needs a new task to start
/// anything, and throws without one. What was thrown is told in the log by
/// its class alone: its message may carry the number or the address.
pub(super) fn launch(env: &mut Env, activity: &JObject, intent: &JObject) -> Result<()> {
    let r = start(env, activity, intent);
    if r.is_err()
        && let Some(thrown) = env.exception_occurred()
    {
        env.exception_clear();
        let kind = kind_of(env, &thrown).unwrap_or_default();
        eprintln!("scour: another app was not started: {kind}");
    }
    r
}

fn kind_of(env: &mut Env, thrown: &JThrowable) -> Option<String> {
    let class = env
        .call_method(
            thrown,
            jni_str!("getClass"),
            jni_sig!("()Ljava/lang/Class;"),
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    let name = env
        .call_method(
            &class,
            jni_str!("getName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    text(env, &name).ok()
}

/// Runs `f` with the activity, which asks for permissions and starts other
/// apps; the context the glue holds is the application, which cannot.
pub(super) fn on_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> io::Result<T> {
    let activity = activity().ok_or(io::ErrorKind::NotConnected)?;
    on_context(|env, _| {
        // SAFETY: the glue's global reference to the activity, alive while
        // it is; a `JObject` does not delete it.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        f(env, &activity)
    })
}

pub(super) fn query<'l>(
    env: &mut Env<'l>,
    resolver: &JObject,
    address: &str,
    columns: &[&str],
    selection: &str,
    args: &[&str],
) -> Result<JObject<'l>> {
    let text = env.new_string(address)?;
    let uri = env
        .call_static_method(
            jni_str!("android/net/Uri"),
            jni_str!("parse"),
            jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
            &[JValue::Object(&text)],
        )?
        .l()?;
    let columns = strings(env, columns.iter().map(|c| (*c).to_owned()))?;
    let selection = env.new_string(selection)?;
    let args: JObject = if args.is_empty() {
        JObject::null()
    } else {
        strings(env, args.iter().map(|a| (*a).to_owned()))?.into()
    };
    let none = JObject::null();
    env.call_method(
        resolver,
        jni_str!("query"),
        jni_sig!("(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;"),
        &[
            JValue::Object(&uri),
            JValue::Object(&columns),
            JValue::Object(&selection),
            JValue::Object(&args),
            JValue::Object(&none),
        ],
    )?
    .l()
}

/// Every row of `cursor` to `each`, each in a frame of its own so a long
/// book does not fill the table of local references; closed after.
pub(super) fn rows(
    env: &mut Env,
    cursor: &JObject,
    mut each: impl FnMut(&mut Env, &JObject) -> Result<()>,
) -> Result<()> {
    if cursor.is_null() {
        return Ok(());
    }
    let mut out = Ok(());
    loop {
        let more = env
            .call_method(cursor, jni_str!("moveToNext"), jni_sig!("()Z"), &[])
            .and_then(|v| v.z());
        match more {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => {
                out = Err(e);
                break;
            }
        }
        if let Err(e) = env.with_local_frame(8, |env| each(env, cursor)) {
            out = Err(e);
            break;
        }
    }
    env.call_method(cursor, jni_str!("close"), jni_sig!("()V"), &[])?;
    out
}

pub(super) fn string(env: &mut Env, cursor: &JObject, column: i32) -> Result<String> {
    let s = env
        .call_method(
            cursor,
            jni_str!("getString"),
            jni_sig!("(I)Ljava/lang/String;"),
            &[JValue::Int(column)],
        )?
        .l()?;
    if s.is_null() {
        return Ok(String::new());
    }
    text(env, &s)
}

pub(super) fn long(env: &mut Env, cursor: &JObject, column: i32) -> Result<i64> {
    env.call_method(
        cursor,
        jni_str!("getLong"),
        jni_sig!("(I)J"),
        &[JValue::Int(column)],
    )?
    .j()
}

fn field(env: &mut Env, obj: &JObject, name: &jni::strings::JNIStr) -> Result<String> {
    let s = env
        .get_field(obj, name, jni_sig!("Ljava/lang/String;"))?
        .l()?;
    if s.is_null() {
        return Ok(String::new());
    }
    text(env, &s)
}
