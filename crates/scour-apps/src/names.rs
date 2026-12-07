//! The launcher list's names as last read, kept beside its icons so a start
//! reads again only what was installed or updated since.

use std::collections::HashMap;
use std::path::Path;

/// An application's name as the list last read it, with the APK it was
/// read from. `loadLabel` opens the APK's resources: 155 of them were
/// mapped at every start, 183 MB, for names that had not changed (7
/// December). An application keeps its name while its APK is the same
/// file; an update installs it under a new path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub source: String,
    pub name: String,
    pub generic: String,
}

/// The names kept in `file`, if they were read under `stamp`: a line for
/// the stamp, then one an application — its id, APK, name and kind, by tabs.
pub(crate) fn read_names(file: &Path, stamp: &str) -> HashMap<String, Named> {
    let Ok(all) = std::fs::read_to_string(file) else {
        return HashMap::new();
    };
    let mut lines = all.lines();
    if lines.next() != Some(stamp) {
        return HashMap::new();
    }
    lines
        .filter_map(|l| {
            let mut f = l.split('\t');
            let id = f.next()?.to_owned();
            let named = Named {
                source: f.next()?.to_owned(),
                name: f.next()?.to_owned(),
                generic: f.next().unwrap_or("").to_owned(),
            };
            Some((id, named))
        })
        .collect()
}

/// The names written whole beside `file` and renamed over it.
pub(crate) fn write_names(file: &Path, stamp: &str, names: &HashMap<String, Named>) {
    let flat = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut out = format!("{}\n", flat(stamp));
    for (id, n) in names {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            flat(id),
            flat(&n.source),
            flat(&n.name),
            flat(&n.generic)
        ));
    }
    let part = file.with_extension(std::process::id().to_string());
    if std::fs::write(&part, out).is_err() || std::fs::rename(&part, file).is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(source: &str, name: &str) -> Named {
        Named {
            source: source.to_owned(),
            name: name.to_owned(),
            generic: "Productivity".to_owned(),
        }
    }

    #[test]
    fn names_kept_are_read_back_in_the_language_they_were_read_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app-names");
        let mut names = HashMap::new();
        names.insert(
            "a.b/a.b.Main".to_owned(),
            named("/data/app/x/base.apk", "Hesap\tmakinesi"),
        );
        names.insert("c.d/c.d.Go".to_owned(), named("/system/app/c.apk", "Saat"));
        write_names(&file, "tr-TR build/1", &names);
        let back = read_names(&file, "tr-TR build/1");
        assert_eq!(back.len(), 2);
        assert_eq!(back["c.d/c.d.Go"], named("/system/app/c.apk", "Saat"));
        // A tab in a name would split its line: it is kept as a space.
        assert_eq!(back["a.b/a.b.Main"].name, "Hesap makinesi");
        // Another language, or another build of the system: read again.
        assert!(read_names(&file, "en-US build/1").is_empty());
        assert!(read_names(&file, "tr-TR build/2").is_empty());
        assert!(read_names(&dir.path().join("none"), "tr-TR build/1").is_empty());
    }
}
