//! A plugin's pages, the way the window asks for them: `is_paged`, then
//! `prepare`, then a page drawn. Its own binary, so the config and cache
//! folders can be pointed at a scratch one before anything reads them.

#[cfg(target_os = "linux")]
#[test]
fn a_file_a_plugin_claims_is_paged_and_its_pages_are_drawn() {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    let d = std::env::temp_dir().join(format!("scour-plugin-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let plugins = d.join("cfg/scour/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    // SAFETY: the one test in this binary, and it sets them before any other
    // thread or any read of them is started.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", d.join("cfg"));
        std::env::set_var("XDG_CACHE_HOME", d.join("cache"));
    }
    if scour_preview::doc::pdf_renderer().is_none() {
        eprintln!("no PDF renderer on this machine: not drawn");
        return;
    }
    // A program beside its plugin that writes a one-page PDF, 200 × 100 pt.
    std::fs::write(
        plugins.join("onepage"),
        "#!/bin/sh\ncat > \"$2\" <<'PDF'\n%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\nPDF\n",
    )
    .unwrap();
    std::fs::set_permissions(
        plugins.join("onepage"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(
        plugins.join("udf.toml"),
        "extensions = [\"udf\"]\ncommand = [\"onepage\", \"{in}\", \"{out}\"]",
    )
    .unwrap();
    // Tried first, by its name, and makes nothing: the next one is tried.
    std::fs::write(
        plugins.join("05-fails.toml"),
        "extensions = [\"udf\"]\ncommand = [\"false\", \"{out}\"]",
    )
    .unwrap();
    let file = d.join("dilekce.udf");
    std::fs::write(&file, "not read by the plugin").unwrap();

    let paged = scour_preview::doc::is_paged(&file);
    let doc = scour_preview::doc::prepare(&file);
    let page = doc
        .as_ref()
        .and_then(|doc| scour_preview::doc::render_page(&doc.pdf_path, 1, 400));
    let said = scour_preview::means(None).plugins;
    let other = scour_preview::doc::is_paged(Path::new("/x/notes.txt"));
    std::fs::remove_dir_all(&d).unwrap();

    assert!(paged && !other);
    let doc = doc.expect("prepared");
    assert_eq!(doc.info.pages, 1);
    assert!((doc.info.aspect - 0.5).abs() < 0.01, "{}", doc.info.aspect);
    let page = page.expect("drawn");
    assert_eq!(page.width, 400);
    assert_eq!(said, "05-fails (.udf), udf (.udf)");
}
