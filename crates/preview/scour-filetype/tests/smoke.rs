use scour_filetype::{by_ext, by_magic, catalog_counts, identify};

#[test]
fn catalog_holds_thousands_of_extensions_and_hundreds_of_magic_signatures() {
    let (formats, exts, magics) = catalog_counts();
    assert!(formats >= 1500, "formats={formats}");
    assert!(exts >= 2000, "exts={exts}");
    assert!(magics >= 600, "magics={magics}");
}

#[test]
fn android_ecosystem_extensions_and_magic_bytes_are_identified() {
    let apk = identify("scour.apk", Some(b"PK\x03\x04\x14\x00"), "tr").expect("apk");
    assert!(apk.name.contains("Android"), "{apk:?}");
    assert!(!apk.magic_mismatch, "APK is a ZIP container: {apk:?}");
    assert!(!apk.container.is_empty());

    for ext in [
        "aab", "xapk", "apks", "apkm", "apex", "aar", "obb", "smali", "crypt15",
    ] {
        let info = by_ext(ext, "tr").unwrap_or_else(|| panic!("missing Android ext: {ext}"));
        assert!(!info.name.is_empty(), "{ext}: {info:?}");
    }

    let dex = identify("classes2.dex", Some(b"dex\n039\0"), "tr").expect("dex");
    assert!(dex.name.contains("Dalvik"), "{dex:?}");
    assert!(!dex.magic_mismatch);

    let boot = identify("boot.img", Some(b"ANDROID!\x10\x20\x00\x00"), "tr").expect("boot.img");
    assert!(boot.name.contains("Android"), "{boot:?}");
    assert!(!boot.magic_mismatch);

    let sparse = identify("system.img", Some(b"\x3a\xff\x26\xed\x01\x00"), "tr").expect("sparse");
    assert!(
        sparse.name.contains("Sparse") || sparse.name.contains("Seyrek"),
        "{sparse:?}"
    );

    let payload = identify("payload.bin", Some(b"CrAU\x00\x00\x00\x02"), "tr").expect("payload");
    assert!(payload.name.contains("OTA"), "{payload:?}");

    let nomedia = identify("/storage/emulated/0/WhatsApp/.nomedia", None, "tr").expect(".nomedia");
    assert!(
        nomedia.name.contains("nomedia") || nomedia.name.contains("Medya"),
        "{nomedia:?}"
    );
}

#[test]
fn magic_bytes_identify_extensionless_files_and_flag_real_mismatches() {
    let mystery = identify("unknown_dump", Some(b"SQLite format 3\0"), "tr").expect("sqlite");
    assert!(
        mystery.name.to_lowercase().contains("sqlite"),
        "{mystery:?}"
    );
    assert!(!mystery.magic_name.is_empty());
    assert!(!mystery.magic_mismatch);

    let fake_jpg =
        identify("tatil.jpg", Some(b"\x89PNG\r\n\x1a\n\x00\x00"), "tr").expect("mismatch");
    assert!(
        fake_jpg.magic_mismatch,
        "PNG bytes inside .jpg must flag mismatch: {fake_jpg:?}"
    );
    assert!(
        fake_jpg.magic_name.to_uppercase().contains("PNG"),
        "{fake_jpg:?}"
    );

    let cad = by_ext("dwg", "tr").expect("dwg");
    assert!(cad.name.contains("AutoCAD"), "{cad:?}");
    assert_eq!(cad.developer, "Autodesk");

    let udf = identify("karar.udf", Some(b"PK\x03\x04"), "tr").expect("udf");
    assert!(udf.name.contains("UYAP"), "{udf:?}");
    assert!(!udf.magic_mismatch);

    let png_magic = by_magic(b"\x89PNG\r\n\x1a\n", "en").expect("png magic");
    assert!(
        png_magic.name.to_uppercase().contains("PNG"),
        "{png_magic:?}"
    );
}

#[test]
fn exact_names_zip_containers_and_curated_formats_never_say_unknown() {
    for exact in ["/src/Makefile", "/app/Dockerfile", "/proj/CMakeLists.txt"] {
        let info =
            identify(exact, None, "tr").unwrap_or_else(|| panic!("missing exact name: {exact}"));
        assert!(
            !info.name.is_empty() && !info.name.to_lowercase().contains("bilinmeyen"),
            "{exact}: {info:?}"
        );
    }
    for zip_ext in [
        "whl",
        "nupkg",
        "vsix",
        "ipa",
        "npz",
        "kra",
        "ora",
        "sketch",
        "fcstd",
        "xmind",
        "procreate",
        "cbz",
        "kmz",
        "jar",
        "xpi",
        "3mf",
        "pt",
    ] {
        let path = format!("/tmp/sample.{zip_ext}");
        let info = identify(&path, Some(b"PK\x03\x04\x14\x00"), "tr")
            .unwrap_or_else(|| panic!("missing zip container ext: {zip_ext}"));
        assert!(
            !info.magic_mismatch,
            ".{zip_ext} is a ZIP container and must not flag PK magic mismatch: {info:?}"
        );
        assert!(
            !info.name.to_lowercase().contains("unknown")
                && !info.name.to_lowercase().contains("bilinmeyen"),
            ".{zip_ext} must not say Unknown: {info:?}"
        );
    }
}
