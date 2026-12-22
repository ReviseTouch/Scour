//! A file locked with a password or a key: that it is, and by what. Nothing
//! else of it can be shown, and its bytes would say nothing.

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::said;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let head = b.head();
    let what = [
        (
            &[0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5][..],
            said("KeePass password database"),
        ),
        (
            &[0x03, 0xd9, 0xa2, 0x9a, 0x65, 0xfb, 0x4b, 0xb5],
            said("KeePass password database"),
        ),
        (b"LUKS\xba\xbe", said("Encrypted disk (LUKS)")),
        (b"-FVE-FS-", said("Encrypted disk (BitLocker)")),
        (b"encrcdsa", said("Encrypted disk image")),
        (b"Salted__", said("File encrypted with OpenSSL")),
        (b"age-encryption.org/", said("File encrypted with age")),
        (b"PWS3", said("Password Safe database")),
    ]
    .into_iter()
    .find(|(start, _)| {
        head.starts_with(start)
            || head
                .get(3..)
                .is_some_and(|h| h.starts_with(b"-FVE-FS-") && start == b"-FVE-FS-")
    })?
    .1;
    let mut out = Builder::default();
    out.say_caption(&what);
    out.say(&said(
        "It is locked with a password or a key: what is in it cannot be shown.",
    ));
    out.flush();
    Some(Ok(out.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_file_says_that_it_is() {
        let shown = |b: &[u8]| flow(&Ends::whole(b)).map(|f| f.unwrap().bounded().text());
        let t = shown(b"\x03\xd9\xa2\x9a\x67\xfb\x4b\xb5\x01\0\x04\0").unwrap();
        assert!(t.starts_with("KeePass password database\n"), "{t}");
        assert!(
            shown(b"\xeb\x58\x90-FVE-FS-\0\x02")
                .unwrap()
                .contains("BitLocker")
        );
        assert!(shown(b"Salted").is_none());
    }
}
