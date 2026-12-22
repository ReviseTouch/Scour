//! The public API, against stubs standing in for the desktops' tools.

use scour_hotkey::{Applies, Desktop, Error, Hotkey, Key, KeyError, Modifier, Status, Tools};

fn key(s: &str) -> Key {
    Key::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
}

#[test]
fn the_neutral_spelling_is_read_case_aside_and_written_lowercase() {
    assert_eq!(key("super+f").to_string(), "super+f");
    assert_eq!(key("Super+F").to_string(), "super+f");
    assert_eq!(key("ctrl+alt+s").to_string(), "ctrl+alt+s");
    // Modifiers come out in one order whatever the order typed.
    assert_eq!(
        key("shift+alt+ctrl+super+x").to_string(),
        "super+ctrl+alt+shift+x"
    );
    assert_eq!(key("win+space").to_string(), "super+space");
    assert_eq!(key("Control+Option+Enter").to_string(), "ctrl+alt+return");
    assert_eq!(key("super+F2").to_string(), "super+F2");
    assert_eq!(key("super+f12").to_string(), "super+F12");
    assert_eq!(key("ctrl+\"").to_string(), "ctrl+\"");
    assert_eq!(key("ctrl++").to_string(), "ctrl++");
    assert_eq!(key("f").to_string(), "f");
    assert_eq!(key("ctrl+PgUp").to_string(), "ctrl+pageup");
    assert_eq!(
        key("super+ctrl+x").modifiers(),
        &[Modifier::Super, Modifier::Ctrl]
    );
}

#[test]
fn what_is_not_a_key_is_said_plainly() {
    assert_eq!(Key::parse(""), Err(KeyError::Empty));
    assert_eq!(Key::parse("   "), Err(KeyError::Empty));
    assert_eq!(Key::parse("ctrl+"), Err(KeyError::NoKey));
    assert_eq!(
        Key::parse("hyper+f"),
        Err(KeyError::UnknownModifier("hyper".into()))
    );
    assert!(Key::parse("ctrl+alt+").is_err());
}

#[test]
fn gnome_spelling_round_trips() {
    for (ours, gnome) in [
        ("super+f", "<Super>f"),
        ("ctrl+\"", "<Control>quotedbl"),
        ("super+period", "<Super>period"),
        ("super+.", "<Super>period"),
        ("super+shift+F2", "<Super><Shift>F2"),
        ("ctrl+alt+space", "<Control><Alt>space"),
        ("super+return", "<Super>Return"),
        ("alt+pageup", "<Alt>Page_Up"),
    ] {
        let k = key(ours);
        assert_eq!(k.gnome(), gnome, "{ours}");
        let back = Key::from_gnome(gnome).unwrap_or_else(|| panic!("{gnome}"));
        assert_eq!(back.gnome(), gnome, "{gnome} does not survive a round trip");
    }
    // What GNOME itself writes for a Ctrl key, and what a settings panel writes.
    assert_eq!(
        Key::from_gnome("<Primary><Shift>e").map(|k| k.to_string()),
        Some("ctrl+shift+e".to_owned())
    );
    assert_eq!(Key::from_gnome(""), None);
    assert_eq!(Key::from_gnome("<Super>"), None);
    assert_eq!(Key::from_gnome("<Wat>f"), None);
}

#[test]
fn kde_spelling_round_trips() {
    for (ours, kde) in [
        ("super+f", "Meta+F"),
        ("ctrl+alt+s", "Ctrl+Alt+S"),
        ("super+shift+F2", "Meta+Shift+F2"),
        ("super+space", "Meta+Space"),
        ("ctrl+\"", "Ctrl+\""),
        ("ctrl++", "Ctrl++"),
        ("alt+escape", "Alt+Esc"),
    ] {
        let k = key(ours);
        assert_eq!(k.kde(), kde, "{ours}");
        let back = Key::from_kde(kde).unwrap_or_else(|| panic!("{kde}"));
        assert_eq!(back.kde(), kde, "{kde} does not survive a round trip");
    }
    assert_eq!(Key::from_kde("Hyper+F"), None);
    assert_eq!(Key::from_kde(""), None);
}

#[test]
fn a_sandbox_and_an_unknown_desktop_can_only_name_the_command() {
    let sandbox = Hotkey::new(Tools {
        sandboxed: true,
        gsettings: Some("/usr/bin/gsettings".into()),
        gnome_keys: true,
        ..Tools::default()
    });
    assert_eq!(sandbox.desktop(), Desktop::Flatpak);
    assert!(!sandbox.can_bind());
    assert_eq!(
        sandbox.status(),
        Ok(Status::CannotBind {
            command: "flatpak run com.revisetouch.Scour".into()
        })
    );
    assert_eq!(sandbox.bind(&key("super+f")), Err(Error::Sandboxed));
    assert_eq!(sandbox.clear(), Err(Error::Sandboxed));

    let other = Hotkey::new(Tools {
        desktop_var: "XFCE".into(),
        ..Tools::default()
    });
    assert_eq!(other.desktop(), Desktop::Other);
    assert_eq!(
        other.status(),
        Ok(Status::CannotBind {
            command: "scour-open".into()
        })
    );
    assert_eq!(other.bind(&key("super+f")), Err(Error::Unsupported));
}

#[test]
fn the_command_is_the_window_beside_this_executable_when_there_is_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let gui = dir.path().join("scour-open");
    std::fs::write(&gui, "").expect("write");
    let tools = Tools {
        exe: Some(dir.path().join("scour-tui")),
        ..Tools::default()
    };
    assert_eq!(tools.command(), gui.display().to_string());
    let alone = Tools {
        exe: Some(dir.path().join("elsewhere").join("scour-tui")),
        ..Tools::default()
    };
    assert_eq!(alone.command(), "scour-open");
}

/// Writing a script and starting one are one race: a fork on another test's
/// thread inherits the file still open for writing, and the exec then says
/// `Text file busy`. The tests that start a process take turns.
#[cfg(unix)]
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A `gsettings` that keeps its settings in a file beside itself.
#[cfg(unix)]
fn stub_gsettings(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("gsettings");
    std::fs::write(
        &script,
        r#"#!/bin/bash
db="$(dirname "$0")/db"; touch "$db"
case "$1" in
  get)
    line=$(grep -F -- "$2 $3=" "$db" | head -1)
    if [ -n "$line" ]; then printf '%s\n' "${line#*=}"
    elif [ "$3" = custom-keybindings ]; then echo "@as []"
    else echo "''"; fi ;;
  set)
    grep -v -F -- "$2 $3=" "$db" > "$db.new" || true
    printf '%s %s=%s\n' "$2" "$3" "$4" >> "$db.new"; mv "$db.new" "$db" ;;
  reset-recursively)
    grep -v -F -- "$2 " "$db" > "$db.new" || true; mv "$db.new" "$db" ;;
  *) echo "stub: $*" >&2; exit 1 ;;
esac
"#,
    )
    .expect("write stub");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

#[cfg(unix)]
#[test]
fn gnome_bind_read_rebind_clear() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let gsettings = stub_gsettings(dir.path());
    let hk = Hotkey::new(Tools {
        gsettings: Some(gsettings.clone()),
        gnome_keys: true,
        desktop_var: "GNOME".into(),
        ..Tools::default()
    });
    assert_eq!(hk.desktop(), Desktop::Gnome);
    assert!(hk.can_bind());
    assert_eq!(hk.status(), Ok(Status::Unbound));

    assert_eq!(hk.bind(&key("super+f")), Ok(Applies::Now));
    assert_eq!(hk.status(), Ok(Status::Bound(key("super+f"))));
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(db.contains("binding=<Super>f"), "{db}");
    assert!(db.contains("name=Scour"), "{db}");
    assert!(db.contains("command=scour-open"), "{db}");
    assert!(
        db.contains("custom-keybindings=['/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/scour/']"),
        "{db}"
    );

    // A second binding replaces the first and does not list the entry twice.
    assert_eq!(hk.bind(&key("ctrl+alt+s")), Ok(Applies::Now));
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+alt+s"))));
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    let list = db
        .lines()
        .find(|l| l.contains(" custom-keybindings="))
        .unwrap_or_default();
    assert_eq!(list.matches("custom-keybindings/scour/").count(), 1, "{db}");

    assert_eq!(hk.clear(), Ok(()));
    assert_eq!(hk.status(), Ok(Status::Unbound));
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(db.contains("custom-keybindings=@as []"), "{db}");
    assert!(!db.contains("binding="), "{db}");
    // No extension installed, so the shell's list is left alone.
    assert!(!db.contains("enabled-extensions"), "{db}");
}

#[cfg(unix)]
#[test]
fn gnome_turns_the_extension_on_unless_it_was_turned_off() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let gsettings = stub_gsettings(dir.path());
    std::fs::write(
        dir.path().join("db"),
        "org.gnome.shell enabled-extensions=['gsconnect@andyholmes.github.io']\n",
    )
    .expect("seed");
    let hk = Hotkey::new(Tools {
        gsettings: Some(gsettings),
        gnome_keys: true,
        shell_extension: true,
        ..Tools::default()
    });
    hk.bind(&key("super+f")).expect("bind");
    hk.bind(&key("super+g")).expect("rebind");
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(
        db.contains("enabled-extensions=['gsconnect@andyholmes.github.io', 'scour@scour.local']"),
        "{db}"
    );

    // Somebody switched it off in the Extensions app: that stands.
    std::fs::write(
        dir.path().join("db"),
        "org.gnome.shell disabled-extensions=['scour@scour.local']\n",
    )
    .expect("seed");
    hk.bind(&key("super+f")).expect("bind");
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(!db.contains("enabled-extensions"), "{db}");
}

#[cfg(unix)]
#[test]
fn gnome_leaves_other_peoples_bindings_alone() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let gsettings = stub_gsettings(dir.path());
    std::fs::write(
        dir.path().join("db"),
        "org.gnome.settings-daemon.plugins.media-keys custom-keybindings=['/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/emoji/']\n",
    )
    .expect("seed");
    let hk = Hotkey::new(Tools {
        gsettings: Some(gsettings),
        gnome_keys: true,
        ..Tools::default()
    });
    assert_eq!(hk.status(), Ok(Status::Unbound));
    hk.bind(&key("super+f")).expect("bind");
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(
        db.contains("custom-keybindings=['/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/emoji/', '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/scour/']"),
        "{db}"
    );
    hk.clear().expect("clear");
    let db = std::fs::read_to_string(dir.path().join("db")).expect("db");
    assert!(db.contains("custom-keybindings/emoji/']"), "{db}");
    assert!(!db.contains("scour/"), "{db}");
}

#[cfg(unix)]
#[test]
fn kde_writes_the_launch_key_of_the_desktop_entry() {
    let _turn = one_at_a_time();
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let write = dir.path().join("kwriteconfig6");
    let read = dir.path().join("kreadconfig6");
    std::fs::write(
        &write,
        r#"#!/bin/bash
db="$(dirname "$0")/kdb"; touch "$db"
# --file F --group services --group scour.desktop --key _launch VALUE|--delete
key="$2|$4|$6|$8"
grep -v -F -- "$key=" "$db" > "$db.new" || true
if [ "$9" != --delete ]; then printf '%s=%s\n' "$key" "$9" >> "$db.new"; fi
mv "$db.new" "$db"
"#,
    )
    .expect("write");
    std::fs::write(
        &read,
        r#"#!/bin/bash
db="$(dirname "$0")/kdb"; touch "$db"
line=$(grep -F -- "$2|$4|$6|$8=" "$db" | head -1)
printf '%s\n' "${line#*=}"
"#,
    )
    .expect("write");
    for s in [&write, &read] {
        std::fs::set_permissions(s, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let hk = Hotkey::new(Tools {
        kwriteconfig: Some(write),
        kreadconfig: Some(read),
        desktop_var: "KDE".into(),
        ..Tools::default()
    });
    assert_eq!(hk.desktop(), Desktop::Kde);
    assert_eq!(hk.status(), Ok(Status::Unbound));
    assert_eq!(hk.bind(&key("super+f")), Ok(Applies::AfterLogin));
    let db = std::fs::read_to_string(dir.path().join("kdb")).expect("kdb");
    assert_eq!(
        db.trim(),
        "kglobalshortcutsrc|services|scour.desktop|_launch=Meta+F"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("super+f"))));
    hk.clear().expect("clear");
    assert_eq!(hk.status(), Ok(Status::Unbound));
}

#[test]
fn kde_is_only_kde_when_the_session_says_so() {
    // KDE's tools on a GNOME session: the session wins.
    let tools = Tools {
        gsettings: Some("/usr/bin/gsettings".into()),
        gnome_keys: true,
        kwriteconfig: Some("/usr/bin/kwriteconfig6".into()),
        kreadconfig: Some("/usr/bin/kreadconfig6".into()),
        desktop_var: "GNOME".into(),
        ..Tools::default()
    };
    assert_eq!(tools.desktop(), Desktop::Gnome);
    let tools = Tools {
        desktop_var: "KDE".into(),
        ..tools
    };
    assert_eq!(tools.desktop(), Desktop::Kde);
}

#[test]
fn the_windows_key_with_one_other_is_held_by_a_hook_and_nothing_else_is() {
    assert_eq!(key("super+f").windows_hooked(), Some(0x46));
    assert_eq!(key("super+j").windows_hooked(), Some(0x4a));
    assert!(key("super+f").windows_held());
    for not in ["ctrl+super+f", "super+shift+f", "ctrl+alt+f", "f"] {
        assert_eq!(key(not).windows_hooked(), None, "{not}");
    }
    assert!(key("ctrl+alt+f").windows_held(), "a hot key, not a hook");
    assert!(!key("ctrl+super+f").windows_held());
    assert!(!key("f").windows_held());
    // One of Ctrl, Alt and Shift is enough once Scour registers the key, and
    // punctuation is the keyboard layout's to place: `ctrl+"` is the key
    // left of 1 on a Turkish keyboard.
    assert_eq!(
        key("ctrl+quotedbl").windows_hot(),
        Some((2, scour_hotkey::WinKey::Char('"')))
    );
    assert_eq!(
        key("ctrl+alt+f").windows_hot(),
        Some((3, scour_hotkey::WinKey::Code(0x46)))
    );
    assert_eq!(key("super+f").windows_hot(), None);
    assert!(key("ctrl+quotedbl").windows_held());
}

#[test]
fn a_windows_shortcut_carries_two_of_ctrl_alt_and_shift_and_never_the_windows_key() {
    // The modifiers above the virtual-key code: Shift 1, Ctrl 2, Alt 4, and 8
    // for a key of the cluster beside the letters.
    for (ours, word) in [
        ("ctrl+alt+f", 0x0646),
        ("ctrl+shift+s", 0x0353),
        ("ctrl+alt+shift+F5", 0x0774),
        ("alt+shift+7", 0x0537),
        ("ctrl+alt+space", 0x0620),
        ("ctrl+alt+home", 0x0e24),
        ("ctrl+alt+pageup", 0x0e21),
    ] {
        assert_eq!(key(ours).windows(), Some(word), "{ours}");
        assert_eq!(Key::from_windows(word), Some(key(ours)), "{word:#06x}");
    }
    for refused in [
        "super+f",
        "ctrl+super+f",
        "ctrl+f",
        "f",
        "F5",
        "ctrl+alt+.",
        "ctrl+alt+é",
    ] {
        assert_eq!(key(refused).windows(), None, "{refused}");
    }
    assert_eq!(Key::from_windows(0), None);
    assert_eq!(key(scour_hotkey::WINDOWS_DEFAULT).windows(), Some(0x0646));

    // Asked from another system, the refusal still comes before "not here".
    let windows = Hotkey::new(Tools {
        os: scour_hotkey::Os::Windows,
        ..Tools::default()
    });
    assert_eq!(windows.desktop(), Desktop::Windows);
    assert!(windows.can_bind());
    assert_eq!(windows.tools().command(), "scour-gui.exe");
    assert_eq!(windows.tools().os.examples()[0], "ctrl+alt+f");
    if !cfg!(windows) {
        assert_eq!(
            windows.bind(&key("ctrl+super+f")),
            Err(Error::Refused(scour_hotkey::WINDOWS_REFUSED))
        );
        assert_eq!(windows.bind(&key("ctrl+alt+f")), Err(Error::Unsupported));
        // The Windows key with one other is held by the listener's hook.
        assert_eq!(windows.bind(&key("super+f")), Err(Error::Unsupported));
    }
}

#[test]
fn a_mac_keeps_its_key_in_a_file_and_comes_with_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Scour").join("hotkey");
    let mac = Hotkey::new(Tools {
        os: scour_hotkey::Os::Mac,
        kept: Some(file.clone()),
        ..Tools::default()
    });
    assert_eq!(mac.desktop(), Desktop::Mac);
    assert!(mac.can_bind());
    // Nothing written yet: Control, Option and F.
    assert_eq!(mac.status(), Ok(Status::Bound(key("ctrl+alt+f"))));
    assert_eq!(key("ctrl+alt+f").mac(), Some((0x03, 0x1000 | 0x0800)));
    assert_eq!(key("cmd+shift+f").mac(), Some((0x03, 0x0100 | 0x0200)));
    assert_eq!(key("ctrl+alt+space").mac(), Some((0x31, 0x1000 | 0x0800)));
    assert_eq!(key("super+F12").mac(), Some((0x6f, 0x0100)));
    // A mark has no code of its own: the layout in use says which key makes it.
    assert_eq!(key("ctrl+\"").mac(), None);
    assert_eq!(key("ctrl+\"").mac_char(), Some((0x1000, '"')));
    assert_eq!(key("ctrl+quotedbl").mac_char(), Some((0x1000, '"')));
    assert_eq!(key("cmd+shift+f").mac_char(), None);
    assert_eq!(key("shift+\"").mac_char(), None);

    assert_eq!(mac.bind(&key("ctrl+alt+s")), Ok(Applies::Now));
    assert_eq!(mac.status(), Ok(Status::Bound(key("ctrl+alt+s"))));
    assert_eq!(std::fs::read_to_string(&file).expect("kept"), "ctrl+alt+s");
    // The key left of 1 on a Turkish keyboard, as on Linux and Windows.
    assert_eq!(mac.bind(&key("ctrl+\"")), Ok(Applies::Now));
    assert_eq!(mac.status(), Ok(Status::Bound(key("ctrl+\""))));
    assert_eq!(mac.bind(&key("ctrl+alt+s")), Ok(Applies::Now));
    // Shift alone would take a capital letter from every program; a letter
    // outside ASCII has no key every layout agrees on.
    for refused in ["shift+f", "f", "cmd+é"] {
        assert_eq!(
            mac.bind(&key(refused)),
            Err(Error::Refused(scour_hotkey::MAC_REFUSED)),
            "{refused}"
        );
    }
    assert_eq!(mac.status(), Ok(Status::Bound(key("ctrl+alt+s"))));

    // Cleared is none, and stays none: the file is there and empty.
    assert_eq!(mac.clear(), Ok(()));
    assert_eq!(mac.status(), Ok(Status::Unbound));
    std::fs::write(&file, "what is this").expect("write");
    assert_eq!(mac.status(), Err(Error::Unreadable("what is this".into())));
}

/// A program that writes down what it was told, one call a line.
#[cfg(unix)]
fn recorder(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join(name);
    std::fs::write(
        &script,
        "#!/bin/bash\nprintf '%s\\n' \"$*\" >> \"$(dirname \"$0\")/told\"\n",
    )
    .expect("write stub");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

#[test]
fn the_session_decides_and_gnomes_schema_alone_does_not() {
    // GNOME's schema is installed beside COSMIC, where nothing reads it.
    let with_schema = |session: &str| Tools {
        gsettings: Some("/usr/bin/gsettings".into()),
        gnome_keys: true,
        config_home: Some("/home/a/.config".into()),
        desktop_var: session.into(),
        ..Tools::default()
    };
    for (session, desktop) in [
        ("COSMIC", Desktop::Cosmic),
        ("Hyprland", Desktop::Hyprland),
        ("sway", Desktop::Sway),
        ("i3", Desktop::I3),
        ("X-Cinnamon", Desktop::Cinnamon),
        ("MATE", Desktop::Mate),
        ("ubuntu:GNOME", Desktop::Gnome),
        ("Budgie:GNOME", Desktop::Gnome),
        ("", Desktop::Gnome),
        // Named, and nothing here speaks to it.
        ("niri", Desktop::Other),
        ("XFCE", Desktop::Other),
    ] {
        assert_eq!(with_schema(session).desktop(), desktop, "{session}");
    }
    let xfce = Tools {
        xfconf: Some("/usr/bin/xfconf-query".into()),
        ..with_schema("XFCE")
    };
    assert_eq!(xfce.desktop(), Desktop::Xfce);
}

#[test]
fn cosmic_keeps_its_entry_among_other_peoples() {
    let dir = tempfile::tempdir().expect("tempdir");
    let hk = Hotkey::new(Tools {
        config_home: Some(dir.path().into()),
        desktop_var: "COSMIC".into(),
        ..Tools::default()
    });
    let file = dir
        .path()
        .join("cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom");
    assert_eq!(hk.desktop(), Desktop::Cosmic);
    assert!(hk.can_bind());
    // No file at all, which is how COSMIC starts.
    assert_eq!(hk.status(), Ok(Status::Unbound));

    assert_eq!(hk.bind(&key("ctrl+\"")), Ok(Applies::Now));
    assert_eq!(
        std::fs::read_to_string(&file).expect("custom"),
        "{\n    (modifiers: [Ctrl], key: \"quotedbl\"): Spawn(\"scour-open\"),\n}\n"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+\""))));

    // The Settings application's own layout, with an entry of somebody's and
    // another of Scour's programs on a key of its own.
    std::fs::write(
        &file,
        r#"{
    (
        modifiers: [
            Super,
        ],
        key: "e",
    ): Spawn("nautilus"),
    (modifiers: [Ctrl], key: "quotedbl"): Spawn("/old/place/scour-open"),
    (modifiers: [Super, Shift], key: "t"): Spawn("ptyxis -- scour-tui"),
}"#,
    )
    .expect("seed");
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+\""))));
    assert_eq!(
        hk.others(),
        vec![("ptyxis -- scour-tui".to_owned(), key("super+shift+t"))]
    );
    assert_eq!(hk.bind(&key("super+shift+F2")), Ok(Applies::Now));
    let text = std::fs::read_to_string(&file).expect("custom");
    assert!(
        text.contains("key: \"e\",\n    ): Spawn(\"nautilus\"),"),
        "{text}"
    );
    assert!(text.contains("Spawn(\"ptyxis -- scour-tui\")"), "{text}");
    assert!(!text.contains("/old/place"), "{text}");
    assert!(
        text.contains("(modifiers: [Super, Shift], key: \"F2\"): Spawn(\"scour-open\"),"),
        "{text}"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("super+shift+F2"))));

    hk.clear().expect("clear");
    assert_eq!(hk.status(), Ok(Status::Unbound));
    let text = std::fs::read_to_string(&file).expect("custom");
    assert!(text.contains("Spawn(\"nautilus\")"), "{text}");
    assert!(!text.contains("Spawn(\"scour-open\")"), "{text}");

    // A file that is not a map is not written over.
    std::fs::write(&file, "something else").expect("seed");
    assert!(matches!(
        hk.bind(&key("super+f")),
        Err(Error::Unreadable(_))
    ));
    assert_eq!(
        std::fs::read_to_string(&file).expect("custom"),
        "something else"
    );
}

#[cfg(unix)]
#[test]
fn sway_gets_a_line_of_its_own_included_once_and_is_told_at_once() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let msg = recorder(dir.path(), "swaymsg");
    let hk = Hotkey::new(Tools {
        config_home: Some(dir.path().into()),
        swaymsg: Some(msg),
        desktop_var: "sway".into(),
        ..Tools::default()
    });
    assert_eq!(hk.desktop(), Desktop::Sway);
    assert_eq!(hk.status(), Ok(Status::Unbound));
    // No configuration of the person's own: nothing to include the key from.
    assert!(matches!(hk.bind(&key("super+f")), Err(Error::Tool(_))));

    let main = dir.path().join("sway/config");
    std::fs::write(&main, "set $mod Mod4\nbindsym $mod+Return exec foot").expect("seed");
    assert_eq!(hk.bind(&key("super+f")), Ok(Applies::Now));
    assert_eq!(hk.bind(&key("ctrl+\"")), Ok(Applies::Now));
    let own = dir.path().join("sway/config.d/scour.conf");
    let line = std::fs::read_to_string(&own).expect("own");
    assert!(
        line.ends_with("bindsym Ctrl+quotedbl exec scour-open\n"),
        "{line}"
    );
    let text = std::fs::read_to_string(&main).expect("main");
    assert!(
        text.starts_with("set $mod Mod4\nbindsym $mod+Return exec foot\n"),
        "{text}"
    );
    assert_eq!(text.matches("include ").count(), 1, "{text}");
    assert!(
        text.contains(&format!("include {}", own.display())),
        "{text}"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+\""))));

    hk.clear().expect("clear");
    assert_eq!(hk.status(), Ok(Status::Unbound));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("told")).expect("told"),
        "-- bindsym Mod4+f exec scour-open\n\
         -- unbindsym Mod4+f\n\
         -- bindsym Ctrl+quotedbl exec scour-open\n\
         -- unbindsym Ctrl+quotedbl\n"
    );
}

#[cfg(unix)]
#[test]
fn i3_is_told_to_read_again_and_a_config_that_takes_config_d_is_left_alone() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let msg = recorder(dir.path(), "i3-msg");
    let main = dir.path().join("i3/config");
    std::fs::create_dir_all(dir.path().join("i3")).expect("dir");
    let written = "include ~/.config/i3/config.d/*.conf\n";
    std::fs::write(&main, written).expect("seed");
    let hk = Hotkey::new(Tools {
        config_home: Some(dir.path().into()),
        i3msg: Some(msg),
        desktop_var: "i3".into(),
        ..Tools::default()
    });
    assert_eq!(hk.bind(&key("super+f")), Ok(Applies::Now));
    assert_eq!(std::fs::read_to_string(&main).expect("main"), written);
    assert_eq!(hk.status(), Ok(Status::Bound(key("super+f"))));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("told")).expect("told"),
        "-- reload\n"
    );

    // Nobody to tell: written all the same, and working from the next start.
    let quiet = Hotkey::new(Tools {
        config_home: Some(dir.path().into()),
        desktop_var: "i3".into(),
        ..Tools::default()
    });
    assert_eq!(quiet.bind(&key("super+g")), Ok(Applies::AfterLogin));
}

#[cfg(unix)]
#[test]
fn hyprland_is_bound_in_its_old_configuration_and_named_in_lua() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let ctl = recorder(dir.path(), "hyprctl");
    let hk = Hotkey::new(Tools {
        config_home: Some(dir.path().into()),
        hyprctl: Some(ctl),
        desktop_var: "Hyprland".into(),
        ..Tools::default()
    });
    assert_eq!(hk.desktop(), Desktop::Hyprland);
    // Nothing configured yet.
    assert!(!hk.can_bind());

    let main = dir.path().join("hypr/hyprland.conf");
    std::fs::create_dir_all(dir.path().join("hypr")).expect("dir");
    std::fs::write(&main, "$mainMod = SUPER\n").expect("seed");
    assert!(hk.can_bind());
    assert_eq!(hk.status(), Ok(Status::Unbound));
    assert_eq!(hk.bind(&key("super+shift+f")), Ok(Applies::Now));
    assert_eq!(hk.bind(&key("ctrl+\"")), Ok(Applies::Now));
    let own = dir.path().join("hypr/scour.conf");
    let line = std::fs::read_to_string(&own).expect("own");
    assert!(
        line.ends_with("bind = CTRL, quotedbl, exec, scour-open\n"),
        "{line}"
    );
    let text = std::fs::read_to_string(&main).expect("main");
    assert_eq!(text.matches("source = ").count(), 1, "{text}");
    assert!(
        text.contains(&format!("source = {}", own.display())),
        "{text}"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+\""))));
    hk.clear().expect("clear");
    assert_eq!(hk.status(), Ok(Status::Unbound));

    // A Lua configuration is a program: read by nobody here, written by nobody.
    std::fs::write(dir.path().join("hypr/hyprland.lua"), "").expect("lua");
    assert!(!hk.can_bind());
    assert_eq!(
        hk.status(),
        Ok(Status::CannotBind {
            command: "scour-open".into()
        })
    );
    assert_eq!(hk.bind(&key("super+f")), Err(Error::Unsupported));
}

#[cfg(unix)]
#[test]
fn xfce_names_the_property_by_the_combination() {
    let _turn = one_at_a_time();
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let xfconf = dir.path().join("xfconf-query");
    // -c CHANNEL, then: -l -v | -p PROP -r | -p PROP -n -t string -s VALUE
    std::fs::write(
        &xfconf,
        r#"#!/bin/bash
db="$(dirname "$0")/xdb"; touch "$db"
shift 2
case "$1" in
  -l) cat "$db" ;;
  -p)
    grep -v -F -- "$2  " "$db" > "$db.new" || true
    if [ "$3" = -n ]; then printf '%s  %s\n' "$2" "$7" >> "$db.new"; fi
    mv "$db.new" "$db" ;;
  *) echo "stub: $*" >&2; exit 1 ;;
esac
"#,
    )
    .expect("write");
    std::fs::set_permissions(&xfconf, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::write(
        dir.path().join("xdb"),
        "/commands/custom/override  true\n/commands/custom/<Super>e  thunar\n",
    )
    .expect("seed");
    let hk = Hotkey::new(Tools {
        xfconf: Some(xfconf),
        desktop_var: "XFCE".into(),
        ..Tools::default()
    });
    assert_eq!(hk.desktop(), Desktop::Xfce);
    assert_eq!(hk.status(), Ok(Status::Unbound));
    assert_eq!(hk.bind(&key("super+f")), Ok(Applies::Now));
    assert_eq!(hk.bind(&key("ctrl+\"")), Ok(Applies::Now));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("xdb")).expect("xdb"),
        "/commands/custom/override  true\n\
         /commands/custom/<Super>e  thunar\n\
         /commands/custom/<Primary>quotedbl  scour-open\n"
    );
    assert_eq!(hk.status(), Ok(Status::Bound(key("ctrl+\""))));
    hk.clear().expect("clear");
    assert_eq!(hk.status(), Ok(Status::Unbound));
}

#[cfg(unix)]
#[test]
fn cinnamon_and_mate_are_gnomes_way_under_their_own_names() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("tempdir");
    let gsettings = stub_gsettings(dir.path());
    let on = |session: &str| {
        Hotkey::new(Tools {
            gsettings: Some(gsettings.clone()),
            desktop_var: session.into(),
            ..Tools::default()
        })
    };
    let db = || std::fs::read_to_string(dir.path().join("db")).expect("db");

    let cinnamon = on("X-Cinnamon");
    std::fs::write(
        dir.path().join("db"),
        "org.cinnamon.desktop.keybindings custom-list=['custom0']\n",
    )
    .expect("seed");
    assert_eq!(cinnamon.status(), Ok(Status::Unbound));
    assert_eq!(cinnamon.bind(&key("super+f")), Ok(Applies::Now));
    assert!(
        db().contains("custom-list=['custom0', 'scour']"),
        "{}",
        db()
    );
    assert!(
        db().contains("custom-keybindings/scour/ binding=['<Super>f']"),
        "{}",
        db()
    );
    assert!(
        db().contains("custom-keybindings/scour/ command=scour-open"),
        "{}",
        db()
    );
    assert_eq!(cinnamon.status(), Ok(Status::Bound(key("super+f"))));
    cinnamon.clear().expect("clear");
    assert_eq!(cinnamon.status(), Ok(Status::Unbound));
    assert!(db().contains("custom-list=['custom0']"), "{}", db());

    let mate = on("MATE");
    assert_eq!(mate.status(), Ok(Status::Unbound));
    assert_eq!(mate.bind(&key("super+shift+f")), Ok(Applies::Now));
    assert!(
        db().contains("keybindings/scour/ binding=<Mod4><Shift>f"),
        "{}",
        db()
    );
    assert!(
        db().contains("keybindings/scour/ action=scour-open"),
        "{}",
        db()
    );
    assert_eq!(mate.status(), Ok(Status::Bound(key("super+shift+f"))));
    mate.clear().expect("clear");
    assert_eq!(mate.status(), Ok(Status::Unbound));
}
