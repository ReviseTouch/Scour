use super::*;

/// A chunk: its name, its size, its bytes, padded to an even length.
fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn form(kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body = kind.to_vec();
    for p in parts {
        body.extend(p);
    }
    chunk(b"FORM", &body)
}

/// A page's INFO: width, height, version, 300 dpi, gamma, `flags`.
fn page(w: u16, h: u16, flags: u8) -> Vec<u8> {
    let mut info = Vec::new();
    info.extend(w.to_be_bytes());
    info.extend(h.to_be_bytes());
    info.extend([26, 0]);
    info.extend(300u16.to_le_bytes());
    info.extend([22, flags]);
    form(b"DJVU", &[chunk(b"INFO", &info), chunk(b"Sjbz", &[0; 7])])
}

fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("scour-djvu-{}-{name}", std::process::id()));
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn a_bundled_document_is_counted_by_its_pages_not_its_shared_parts() {
    let mut bytes = b"AT&T".to_vec();
    bytes.extend(form(
        b"DJVM",
        &[
            chunk(b"DIRM", &[0x81, 0, 4, 1, 2, 3]),
            form(b"DJVI", &[chunk(b"Djbz", &[1, 2, 3])]),
            page(2550, 3300, 1),
            page(3300, 2550, 1),
            page(3300, 2550, 1),
        ],
    ));
    let p = file("bundled.djvu", &bytes);
    let info = own_info(&p);
    std::fs::remove_file(&p).unwrap();
    let info = info.unwrap();
    assert_eq!(info.pages, 3);
    assert!(
        (info.aspect - 3300.0 / 2550.0).abs() < 1e-4,
        "{}",
        info.aspect
    );
}

#[test]
fn a_page_turned_a_quarter_is_measured_as_it_is_shown() {
    let mut bytes = b"AT&T".to_vec();
    bytes.extend(page(2550, 3300, 6));
    let p = file("turned.djvu", &bytes);
    let info = own_info(&p);
    std::fs::remove_file(&p).unwrap();
    let info = info.unwrap();
    assert_eq!(info.pages, 1);
    assert!(
        (info.aspect - 2550.0 / 3300.0).abs() < 1e-4,
        "{}",
        info.aspect
    );
}

#[test]
fn an_index_whose_pages_lie_elsewhere_is_not_counted_here() {
    let mut bytes = b"AT&T".to_vec();
    bytes.extend(form(b"DJVM", &[chunk(b"DIRM", &[0x01, 0, 1, 0])]));
    let p = file("index.djvu", &bytes);
    let info = own_info(&p);
    std::fs::remove_file(&p).unwrap();
    assert_eq!(info, None);
}
