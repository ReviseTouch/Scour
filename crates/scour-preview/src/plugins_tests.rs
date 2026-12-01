use super::*;

const UDF: &str = r#"
name       = "UYAP UDF"
extensions = [".UDF"]
command    = ["udf-convert", "{in}", "{out}"]
[env]
COLPAN_PDF_ENGINE = "rust"
COLPAN_RUST_FONT_ALIASES = "{dir}/fonts.json"
"#;

/// A folder of this test's own under the system's temporary one, emptied.
fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("scour-plugins-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_plugin_is_read_as_written_and_its_extensions_as_a_name_ends() {
    let p = parse(Path::new("/c/plugins/udf.toml"), UDF).unwrap();
    assert_eq!(p.name, "UYAP UDF");
    assert_eq!(p.extensions, ["udf"]);
    assert_eq!(p.command, ["udf-convert", "{in}", "{out}"]);
    assert_eq!(p.timeout, Duration::from_secs(TIMEOUT));
    assert_eq!(p.env.len(), 2);
    // Unnamed, it is called by its file.
    let bare = parse(
        Path::new("/c/plugins/cad.toml"),
        "extensions = [\"dwg\"]\ncommand = [\"x\", \"{in}\", \"{out}\"]\ntimeout = 60",
    )
    .unwrap();
    assert_eq!((bare.name.as_str(), bare.timeout.as_secs()), ("cad", 60));
}

#[test]
fn a_plugin_that_could_not_work_is_refused_and_says_why() {
    let f = Path::new("/c/plugins/x.toml");
    let refused = |text: &str, says: &str| {
        let why = parse(f, text).unwrap_err();
        assert!(why.contains(says), "{text:?} → {why}");
    };
    let cmd = "command = [\"x\", \"{in}\", \"{out}\"]";
    refused(
        "extensions = [\"udf\"]\ncommand = [\"x\", \"{in}\"]",
        "{out}",
    );
    refused(&format!("extensions = []\n{cmd}"), "extensions");
    refused(&format!("extensions = [\"a.b\"]\n{cmd}"), "extensions");
    refused(
        &format!("extensions = [\"udf\"]\n{cmd}\noutput = \"png\""),
        "pdf",
    );
    refused(
        &format!("extensions = [\"udf\"]\n{cmd}\ntimeout = 0"),
        "timeout",
    );
    refused(
        &format!("extensions = [\"udf\"]\n{cmd}\ntimeout = 999"),
        "timeout",
    );
    refused(
        "extensions = [\"udf\"]\ncommand = [\"\", \"{out}\"]",
        "command",
    );
    // A misspelt key is not passed over in silence.
    refused(&format!("extension = [\"udf\"]\n{cmd}"), "extension");
}

#[test]
fn a_folder_is_read_by_name_and_a_bad_file_does_not_hide_the_rest() {
    let d = scratch("load");
    std::fs::write(d.join("b-udf.toml"), UDF).unwrap();
    std::fs::write(
        d.join("a-udf.toml"),
        UDF.replace("UYAP UDF", "first").as_str(),
    )
    .unwrap();
    std::fs::write(d.join("c-broken.toml"), "extensions = [").unwrap();
    std::fs::write(d.join("notes.txt"), "not a plugin").unwrap();
    let got = load(&d);
    std::fs::remove_dir_all(&d).unwrap();
    let names: Vec<&str> = got.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["first", "UYAP UDF"]);
    assert_eq!(got.problems.len(), 1);
    assert!(got.problems[0].0.ends_with("c-broken.toml"));
    assert_eq!(load(Path::new("/no/such/folder")), Loaded::default());
}

#[test]
fn the_command_fills_in_the_file_the_pdf_and_the_folder() {
    let p = parse(Path::new("/c/plugins/udf.toml"), UDF).unwrap();
    let cmd = p.command_for(Path::new("/d/dava.udf"), Path::new("/k/1.part.pdf"));
    // Not beside the plugin: found on PATH, as named.
    assert_eq!(cmd.get_program(), "udf-convert");
    let args: Vec<_> = cmd.get_args().collect();
    assert_eq!(args, ["/d/dava.udf", "/k/1.part.pdf"]);
    let env: Vec<_> = cmd.get_envs().collect();
    use std::ffi::OsStr;
    assert!(env.contains(&(
        OsStr::new("COLPAN_RUST_FONT_ALIASES"),
        Some(OsStr::new("/c/plugins/fonts.json"))
    )));
}

#[test]
fn a_program_lying_beside_its_plugin_is_run_from_there() {
    let d = scratch("beside");
    let file = d.join("udf.toml");
    std::fs::write(&file, UDF).unwrap();
    let name = if cfg!(windows) {
        "udf-convert.exe"
    } else {
        "udf-convert"
    };
    std::fs::write(d.join(name), "").unwrap();
    let p = parse(&file, UDF).unwrap();
    let program = p
        .command_for(Path::new("a.udf"), Path::new("a.pdf"))
        .get_program()
        .to_owned();
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!(PathBuf::from(program), d.join(name));
}

/// A plugin that is a shell script: it counts its runs, and writes a PDF's
/// first bytes, or nothing when the file is named `bad`.
#[cfg(unix)]
#[test]
fn a_made_pdf_is_kept_and_one_that_failed_is_not_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let d = scratch("make");
    let script = d.join("make.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\necho run >> \"$(dirname \"$0\")/runs\"\ncase \"$1\" in *bad*) exit 1;; esac\nprintf '%%PDF-1.7\\n' > \"$2\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let toml = "extensions = [\"udf\"]\ncommand = [\"make.sh\", \"{in}\", \"{out}\"]\ntimeout = 5";
    std::fs::write(d.join("p.toml"), toml).unwrap();
    let plugin = parse(&d.join("p.toml"), toml).unwrap();
    let (good, bad, kept) = (d.join("good.udf"), d.join("bad.udf"), d.join("kept"));
    std::fs::write(&good, "x").unwrap();
    std::fs::write(&bad, "x").unwrap();
    let runs = || {
        std::fs::read_to_string(d.join("runs"))
            .unwrap_or_default()
            .lines()
            .count()
    };

    let made = make_in(&plugin, &good, &kept).expect("made");
    assert!(is_pdf(&made) && made.starts_with(&kept));
    assert_eq!(make_in(&plugin, &good, &kept), Some(made.clone()));
    assert_eq!(runs(), 1, "the second is the one kept");

    assert_eq!(make_in(&plugin, &bad, &kept), None);
    assert_eq!(make_in(&plugin, &bad, &kept), None);
    assert_eq!(runs(), 2, "a failure is not tried again");
    // Nothing half made is left beside what was kept.
    let left: Vec<_> = std::fs::read_dir(&kept)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!(left, [made]);
}

/// A plugin that writes SVG pages into the folder it is given: kept as a
/// folder, and one that writes none is a failure.
#[cfg(unix)]
#[test]
fn a_plugins_svg_pages_are_kept_as_a_folder() {
    use std::os::unix::fs::PermissionsExt;
    let d = scratch("svgpages");
    let script = d.join("pages.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$1\" in *empty*) exit 0;; esac\nfor n in 1 2; do printf '<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\"/>' > \"$2/$n.svg\"; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let toml =
        "extensions = [\"udf\"]\ncommand = [\"pages.sh\", \"{in}\", \"{out}\"]\noutput = \"svg\"";
    std::fs::write(d.join("p.toml"), toml).unwrap();
    let plugin = parse(&d.join("p.toml"), toml).unwrap();
    assert_eq!(plugin.output, Output::Svg);
    let (good, empty, kept) = (d.join("good.udf"), d.join("empty.udf"), d.join("kept"));
    std::fs::write(&good, "x").unwrap();
    std::fs::write(&empty, "x").unwrap();

    let made = make_in(&plugin, &good, &kept).expect("made");
    let folder = made.is_dir();
    let info = crate::pages::svg_info(&made);
    // Exited cleanly having written nothing: no pages, nothing kept.
    let none = make_in(&plugin, &empty, &kept);
    let left = std::fs::read_dir(&kept).unwrap().count();
    std::fs::remove_dir_all(&d).unwrap();
    assert!(folder);
    assert_eq!(info.map(|i| i.pages), Some(2));
    assert_eq!(none, None);
    assert_eq!(left, 1);
}
