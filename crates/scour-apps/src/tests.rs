use super::*;

#[test]
fn a_program_file_is_called_by_its_name_without_version_or_machine() {
    for (file, name) in [
        ("Krita-5.2.2-x86_64.AppImage", "Krita"),
        ("Obsidian-1.4.16.AppImage", "Obsidian"),
        ("balenaEtcher-1.18.11-x64.AppImage", "balenaEtcher"),
        ("obsidian_1.4.16.exe", "obsidian"),
        ("FirefoxPortable.exe", "FirefoxPortable"),
        ("Notepad++.exe", "Notepad++"),
        ("vlc-v3.0.20.exe", "vlc"),
        ("Visual Studio Code.app", "Visual Studio Code"),
        ("7z.exe", "7z"),
        ("2048.AppImage", "2048"),
        ("upx", "upx"),
    ] {
        assert_eq!(tidy_name(file), name, "{file}");
    }
}

#[test]
fn starts_are_counted_and_survive_a_second_reader() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("runs.tsv");
    let mut a = Runs::open(&at);
    assert_eq!(a.get("firefox.desktop"), None);
    a.record("firefox.desktop", None, 100).unwrap();
    // Another face counts meanwhile: the first reads the file before writing.
    let mut b = Runs::open(&at);
    b.record("firefox.desktop", None, 200).unwrap();
    a.record("/opt/a b\tc/x.AppImage", Some((5, 7)), 300)
        .unwrap();
    let again = Runs::open(&at);
    assert_eq!(again.get("firefox.desktop").unwrap().count, 2);
    assert_eq!(again.get("firefox.desktop").unwrap().last, 200);
    let p = again.get("/opt/a b\tc/x.AppImage").unwrap();
    assert_eq!((p.count, p.size, p.modified), (1, 5, 7));
    assert_eq!(again.iter().count(), 2);
}

#[test]
fn a_program_file_is_trusted_until_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("runs.tsv");
    let program = dir.path().join("tool.AppImage");
    std::fs::write(&program, b"one").unwrap();
    let mut runs = Runs::open(&at);
    assert!(!runs.trusted(&program));
    let id = program.to_string_lossy().into_owned();
    runs.record(&id, stamp(&program), 1).unwrap();
    assert!(runs.trusted(&program));
    std::fs::write(&program, b"another").unwrap();
    assert!(
        !runs.trusted(&program),
        "a replaced file is asked about again"
    );
}

/// An entry that starts `program`, as the system's reading would make it.
#[cfg(unix)]
fn entry(name: &str, program: &Path) -> App {
    App {
        id: format!("{name}.desktop"),
        name: name.into(),
        generic: String::new(),
        also: Vec::new(),
        icon: String::new(),
        from: From::Installed,
        path: PathBuf::from(format!("/usr/share/applications/{name}.desktop")),
        actions: Vec::new(),
        start: Start::Words {
            words: vec![
                "env".into(),
                "A=1".into(),
                program.to_string_lossy().into_owned(),
                "--x".into(),
            ],
            terminal: false,
        },
    }
}

#[cfg(unix)]
#[test]
fn a_program_file_stands_once_and_not_beside_the_entry_that_starts_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    for d in ["apps", "dl", "tools"] {
        std::fs::create_dir(at(d)).unwrap();
    }
    let write = |p: &str, body: &[u8]| {
        std::fs::write(at(p), body).unwrap();
        std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    write("apps/Sign-1.0.AppImage", b"sign");
    // The download it was put away from: the same name and size.
    write("dl/Sign-1.0.AppImage", b"sign");
    write("tools/Code-3.1-x64.AppImage", b"code");
    // A link to it, as `Code.AppImage` beside it.
    std::os::unix::fs::symlink(at("tools/Code-3.1-x64.AppImage"), at("tools/Code.AppImage"))
        .unwrap();
    // The same name but another program: kept.
    write("dl/Code-3.1-x64.AppImage", b"another");
    let installed = [entry("Sign", &at("apps/Sign-1.0.AppImage"))];
    assert_eq!(installed[0].place(), at("apps/Sign-1.0.AppImage"));
    let got = program_files(
        &installed,
        [
            "dl/Sign-1.0.AppImage",
            "tools/Code.AppImage",
            "tools/Code-3.1-x64.AppImage",
            "dl/Code-3.1-x64.AppImage",
            "tools/gone.AppImage",
        ]
        .map(at),
    );
    let paths: Vec<PathBuf> = got.iter().map(|a| a.path.clone()).collect();
    assert_eq!(
        paths,
        [at("tools/Code.AppImage"), at("dl/Code-3.1-x64.AppImage")]
    );
    assert!(
        got.iter()
            .all(|a| a.from == From::Portable && a.place() == a.path)
    );
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn an_entry_naming_its_program_bare_is_placed_where_path_finds_it() {
    let sh = entry("Shell", Path::new("sh"));
    let place = sh.place();
    assert!(place.is_absolute() && place.ends_with("sh"), "{place:?}");
    let mut flat = entry("Flat", Path::new("/usr/bin/flatpak"));
    flat.from = From::Flatpak;
    assert_eq!(flat.place(), flat.path, "a Flatpak is where its entry is");
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod linux_tests {
    use super::super::linux::*;
    use super::*;

    #[test]
    fn an_entry_meant_for_another_desktop_is_not_listed() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let here = s(&["ubuntu", "GNOME"]);
        assert!(shown_here(&[], &[], &here));
        assert!(shown_here(&s(&["GNOME"]), &[], &here));
        assert!(!shown_here(&s(&["KDE"]), &[], &here));
        assert!(!shown_here(&[], &s(&["gnome"]), &here));
        assert!(shown_here(&[], &s(&["KDE"]), &[]));
    }

    #[test]
    fn where_an_entry_lives_says_how_it_was_installed() {
        assert_eq!(
            from_path(Path::new(
                "/var/lib/flatpak/exports/share/applications/org.gimp.GIMP.desktop"
            )),
            From::Flatpak
        );
        assert_eq!(
            from_path(Path::new("/var/lib/snapd/desktop/applications/x.desktop")),
            From::Snap
        );
        assert_eq!(
            from_path(Path::new("/usr/share/applications/firefox.desktop")),
            From::Installed
        );
    }

    #[test]
    fn a_scope_is_named_as_the_desktop_names_them() {
        let n = unit_name("org.gnome.Nautilus.desktop");
        assert!(n.starts_with("app-scour-org.gnome.Nautilus-"), "{n}");
        assert!(n.ends_with(".scope"));
        let p = unit_name("/home/a/Apps/Krita 5.AppImage");
        assert!(p.starts_with("app-scour-Krita_5.AppImage-"), "{p}");
        assert_ne!(unit_name("x"), unit_name("x"));
    }

    #[test]
    fn this_machines_applications_are_read() {
        let apps = super::super::installed();
        for a in &apps {
            assert!(!a.name.is_empty(), "{}", a.id);
            assert!(a.id.ends_with(".desktop"), "{}", a.id);
        }
    }

    #[test]
    fn an_executable_file_is_an_application_and_a_text_file_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("Tool-1.2-x86_64.AppImage");
        std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
        let app = portable(&tool).unwrap();
        assert_eq!(app.name, "Tool");
        assert_eq!(app.from, From::Portable);
        let note = dir.path().join("note.txt");
        std::fs::write(&note, b"x").unwrap();
        assert!(portable(&note).is_none());
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(portable(&note).is_some());
    }
}

#[test]
fn an_old_icon_gets_a_tile_its_glyph_shows_on() {
    let white = 0xFFFF_FFFF_u32 as i32;
    let red = 0xFFD0_2020_u32 as i32;
    let clear = 0;
    // A white glyph on nothing: a dark tile.
    assert_eq!(crate::tile(&[clear, white, white, clear]), 0xFF3F_3E37);
    // A coloured one, or nothing at all: a light tile.
    assert_eq!(crate::tile(&[clear, red, red, white]), 0xFFF0_EFEB);
    assert_eq!(crate::tile(&[clear, clear]), 0xFFF0_EFEB);
}
