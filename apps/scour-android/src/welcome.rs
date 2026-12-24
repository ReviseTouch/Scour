//! The first screen: what Scour does, the one permission and its button,
//! what is read and what cannot be, and queries to try. Up at start until it
//! is closed once with access given; from the settings at any time.

use crate::text::Words;
use crate::{Example, Phone, Welcome, model};
use slint::ComponentHandle;

/// The queries offered to try, and what each finds: the language's fields
/// as `scour-query`'s table spells them. The second is a message id of its
/// own, so a reader's language gets a word of its own to look for.
pub(crate) const EXAMPLES: &[(&str, &str)] = &[
    (":.pdf", "every PDF"),
    ("content:invoice", "files with the word inside them"),
    ("kind:image dm:7d", "pictures from the last seven days"),
    ("size:>100mb", "files over 100 MB"),
    ("app:", "every app on the phone"),
];

/// The query an example writes, in the reader's language.
pub(crate) fn example(at: usize, t: &Words) -> Option<String> {
    EXAMPLES.get(at).map(|(q, _)| t.get(q))
}

/// The words of the card, and whether access is given.
pub(crate) fn fill(w: &Phone, t: &Words, access: bool) {
    let c = w.global::<Welcome>();
    c.set_title("Scour".into());
    c.set_lead(
        t.get("Finds any file on this phone by its name, its kind or the words inside it, in a few milliseconds.")
            .into(),
    );
    c.set_access_title(t.get("Access to files").into());
    c.set_access_body(
        t.get("Android lets an app read documents, downloads and photos only with one permission, all files access. Nothing of the files leaves the phone: the index is kept in the app's own folder. The network is used for one thing alone, web suggestions while typing, and they are off until turned on in the settings.")
            .into(),
    );
    c.set_access_button(t.get("Allow access to all files").into());
    c.set_access_done(
        t.get("Access is given: every file the system lets an app read is in the index.")
            .into(),
    );
    c.set_access(access);
    c.set_scan_title(t.get("What is read").into());
    c.set_scan_body(
        t.get("The phone's storage and any card in it: every file's name, size and dates, and the text inside documents when a search asks for it. Android/data and Android/obb belong to other apps and stay closed to Scour.")
            .into(),
    );
    c.set_examples_title(t.get("Try").into());
    c.set_examples(model(
        EXAMPLES
            .iter()
            .map(|(q, said)| Example {
                query: t.get(q).into(),
                said: t.get(said).into(),
            })
            .collect(),
    ));
    c.set_start(t.get(if access { "Start" } else { "Not now" }).into());
}

/// How far the index is, under what is read.
pub(crate) fn scan_state(w: &Phone, said: &str) {
    w.global::<Welcome>().set_scan_state(said.into());
}
