use super::*;
use scour_flow::Block;

fn sheets(flow: &Flow) -> Vec<(String, Vec<Vec<String>>)> {
    flow.blocks
        .iter()
        .map(|b| {
            let Block::Sheet(s) = b else {
                panic!("a sheet");
            };
            let rows = s
                .rows
                .iter()
                .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
                .collect();
            (s.name.clone(), rows)
        })
        .collect()
}

fn fact<'a>(sheet: &'a [Vec<String>], key: &str) -> &'a str {
    sheet
        .iter()
        .find(|r| r[0] == key)
        .map_or("", |r| r[1].as_str())
}

/// `bytes` as a file of its own, opened.
fn file(name: &str, bytes: &[u8]) -> (File, u64) {
    let path = std::env::temp_dir().join(format!("scour-package-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let file = File::open(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    (file, bytes.len() as u64)
}

fn tar_entry(name: &str, data: &[u8], kind: u8) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..108].copy_from_slice(b"0000644\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[136..148].copy_from_slice(format!("{:011o}\0", 1_764_335_040).as_bytes());
    h[156] = kind;
    h[257..263].copy_from_slice(b"ustar\0");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = h.to_vec();
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
    out
}

fn ar_member(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        0,
        0,
        0,
        100_644,
        data.len()
    )
    .into_bytes();
    out.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        out.push(b'\n');
    }
    out
}

#[test]
fn a_debian_package_is_its_control_fields_and_its_files() {
    let control = b"Package: hello\nVersion: 2.10-3\nArchitecture: amd64\n\
Installed-Size: 12\nDepends: libc6 (>= 2.34)\nDescription: example package\n \
It says hello.\n .\n And nothing more.\n";
    let mut control_tar = tar_entry("./", b"", b'5');
    control_tar.extend(tar_entry("./control", control, b'0'));
    control_tar.extend([0u8; 1024]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut gz, &control_tar).unwrap();
    let mut data = tar_entry("./", b"", b'5');
    data.extend(tar_entry("./usr/bin/", b"", b'5'));
    data.extend(tar_entry("./usr/bin/hello", b"#!/bin/sh\n", b'0'));
    data.extend([0u8; 1024]);
    let mut bytes = b"!<arch>\n".to_vec();
    bytes.extend(ar_member("debian-binary", b"2.0\n"));
    bytes.extend(ar_member("control.tar.gz", &gz.finish().unwrap()));
    bytes.extend(ar_member("data.tar", &data));
    let (f, len) = file("a.deb", &bytes);
    let got = sheets(&deb(&f, len).unwrap());
    assert_eq!(got[0].0, "Package");
    let facts = &got[0].1;
    assert_eq!(fact(facts, "Package"), "hello");
    assert_eq!(fact(facts, "Version"), "2.10-3");
    assert_eq!(fact(facts, "Installed-Size"), "12 KB (12,288 bytes)");
    assert_eq!(fact(facts, "Description"), "example package");
    let more: Vec<&str> = facts
        .iter()
        .skip_while(|r| r[0] != "Description")
        .skip(1)
        .map(|r| r[1].as_str())
        .collect();
    assert_eq!(more, ["It says hello.", "", "And nothing more."]);
    assert_eq!(got[1].0, "Files");
    let names: Vec<&str> = got[1].1.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(names, ["Name", "usr/bin/", "usr/bin/hello"]);
    assert_eq!(got[1].1[2][1], "10 B");
}

/// An RPM header holding `tags`: each a tag, its type, its count and its bytes.
fn rpm_header(tags: &[(u32, u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut index: Vec<u8> = Vec::new();
    let mut store: Vec<u8> = Vec::new();
    for (tag, kind, count, bytes) in tags {
        for v in [*tag, *kind, store.len() as u32, *count] {
            index.extend(v.to_be_bytes());
        }
        store.extend(bytes);
    }
    let mut out = vec![0x8e, 0xad, 0xe8, 0x01, 0, 0, 0, 0];
    out.extend((tags.len() as u32).to_be_bytes());
    out.extend((store.len() as u32).to_be_bytes());
    out.extend(index);
    out.extend(store);
    out
}

fn strings(list: &[&str]) -> Vec<u8> {
    list.iter().flat_map(|s| s.bytes().chain([0])).collect()
}

fn ints(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|n| n.to_be_bytes()).collect()
}

#[test]
fn an_rpm_is_its_header_and_its_files() {
    let mut bytes = vec![0xed, 0xab, 0xee, 0xdb, 3, 0];
    bytes.resize(96, 0);
    // A signature that holds nothing, padded to eight bytes as it would be.
    let signature = rpm_header(&[(1000, 7, 4, vec![1, 2, 3, 4])]);
    bytes.extend(&signature);
    bytes.resize(bytes.len().div_ceil(8) * 8, 0);
    bytes.extend(rpm_header(&[
        (1000, 6, 1, strings(&["hello"])),
        (1001, 6, 1, strings(&["2.10"])),
        (1002, 6, 1, strings(&["3.fc41"])),
        (1003, 4, 1, ints(&[1])),
        (1004, 9, 1, strings(&["Says hello"])),
        (
            1005,
            9,
            1,
            strings(&["The program says hello.\nThen it stops."]),
        ),
        (1022, 6, 1, strings(&["x86_64"])),
        (1009, 4, 1, ints(&[5000])),
        (
            1049,
            8,
            3,
            strings(&["libc.so.6", "rpmlib(PayloadIsZstd)", "/bin/sh"]),
        ),
        (1116, 4, 2, ints(&[0, 1])),
        (1117, 8, 2, strings(&["bin", "hello"])),
        (1118, 8, 2, strings(&["/usr/", "/usr/bin/"])),
        (1028, 4, 2, ints(&[4096, 1234])),
        (
            1030,
            3,
            2,
            [0o40_755u16, 0o100_755]
                .iter()
                .flat_map(|m| m.to_be_bytes())
                .collect(),
        ),
        (1034, 4, 2, ints(&[1_764_335_040, 1_764_335_040])),
    ]));
    let (f, len) = file("a.rpm", &bytes);
    let got = sheets(&rpm(&f, len).unwrap());
    let facts = &got[0].1;
    assert_eq!(fact(facts, "Name"), "hello");
    assert_eq!(fact(facts, "Version"), "1:2.10-3.fc41");
    assert_eq!(fact(facts, "Summary"), "Says hello");
    assert_eq!(fact(facts, "Requires"), "libc.so.6, /bin/sh");
    assert_eq!(fact(facts, "Files"), "2");
    assert_eq!(fact(facts, "Description"), "The program says hello.");
    assert_eq!(
        got[1].1[1..],
        [
            vec!["usr/bin/", "", "2025-11-28 13:04"],
            vec!["usr/bin/hello", "1 KB", "2025-11-28 13:04"],
        ]
    );
}

#[test]
fn a_cabinet_is_its_files_named_either_way() {
    // 2026-11-28 13:04, as DOS packs it.
    let (date, time): (u16, u16) = (((2026 - 1980) << 9) | (11 << 5) | 28, (13 << 11) | (4 << 5));
    let mut files = Vec::new();
    for (name, size, utf) in [
        (&b"dir\\a.txt"[..], 5u32, false),
        ("ç.txt".as_bytes(), 7, true),
    ] {
        files.extend(size.to_le_bytes());
        files.extend(0u32.to_le_bytes());
        files.extend(0u16.to_le_bytes());
        files.extend(date.to_le_bytes());
        files.extend(time.to_le_bytes());
        files.extend(if utf { 0x80u16 } else { 0x20 }.to_le_bytes());
        files.extend(name);
        files.push(0);
    }
    let mut bytes = b"MSCF".to_vec();
    bytes.extend(0u32.to_le_bytes());
    bytes.extend((44 + files.len() as u32).to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(44u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend([3, 1]);
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend([0u8; 6]);
    bytes.extend([0u8; 8]); // the one folder
    bytes.extend(files);
    let (f, len) = file("a.cab", &bytes);
    let got = sheets(&cab(&f, len).unwrap());
    assert_eq!(
        got[0].1[1..],
        [
            vec!["dir/a.txt", "5 B", "2026-11-28 13:04"],
            vec!["ç.txt", "7 B", "2026-11-28 13:04"],
        ]
    );
}

/// A directory record: its extent, its size, whether a folder, its name and
/// what its system use area holds.
fn record(extent: u32, size: u32, folder: bool, name: &[u8], system: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 33];
    r[2..6].copy_from_slice(&extent.to_le_bytes());
    r[10..14].copy_from_slice(&size.to_le_bytes());
    // 2025-11-28 14:04 at UTC+1, in quarter hours.
    r[18..25].copy_from_slice(&[125, 11, 28, 14, 4, 0, 4]);
    r[25] = if folder { 2 } else { 0 };
    r[32] = name.len() as u8;
    r.extend(name);
    if name.len().is_multiple_of(2) {
        r.push(0);
    }
    r.extend(system);
    r[0] = r.len() as u8;
    r
}

fn nm(name: &str) -> Vec<u8> {
    let mut e = vec![b'N', b'M', 5 + name.len() as u8, 1, 0];
    e.extend(name.as_bytes());
    e
}

/// A disc of four sectors past the system area: the primary volume, the end
/// of the descriptors, the root and one folder in it.
fn disc(rock: bool) -> Vec<u8> {
    let s = SECTOR as usize;
    let mut d = vec![0u8; 20 * s];
    let p = &mut d[16 * s..17 * s];
    p[0] = 1;
    p[1..6].copy_from_slice(b"CD001");
    p[8..40].copy_from_slice(&[b' '; 32]);
    p[8..13].copy_from_slice(b"LINUX");
    p[40..72].copy_from_slice(&[b' '; 32]);
    p[40..48].copy_from_slice(b"SCOURISO");
    p[80..84].copy_from_slice(&20u32.to_le_bytes());
    p[128..130].copy_from_slice(&2048u16.to_le_bytes());
    let root = record(18, 2048, true, &[0], &[]);
    p[156..156 + 34].copy_from_slice(&root[..34]);
    p[813..830].copy_from_slice(b"2025112814040000\x04");
    let t = &mut d[17 * s..18 * s];
    t[0] = 255;
    t[1..6].copy_from_slice(b"CD001");
    let sp: &[u8] = if rock {
        &[b'S', b'P', 7, 1, 0xbe, 0xef, 0]
    } else {
        &[]
    };
    let named = |name: &str| if rock { nm(name) } else { Vec::new() };
    let mut root = record(18, 2048, true, &[0], sp);
    root.extend(record(18, 2048, true, &[1], &[]));
    root.extend(record(19, 2048, true, b"DOCS", &named("Docs")));
    root.extend(record(0, 1234, false, b"README.MD;1", &named("ReadMe.md")));
    d[18 * s..18 * s + root.len()].copy_from_slice(&root);
    let mut docs = record(19, 2048, true, &[0], &[]);
    docs.extend(record(18, 2048, true, &[1], &[]));
    docs.extend(record(0, 10, false, b"A.;1", &named("a")));
    d[19 * s..19 * s + docs.len()].copy_from_slice(&docs);
    d
}

#[test]
fn a_disc_is_its_volume_and_its_tree_rock_ridge_named_or_not() {
    for (rock, names) in [
        (true, ["Docs/", "Docs/a", "ReadMe.md"]),
        (false, ["DOCS/", "DOCS/A", "README.MD"]),
    ] {
        let (f, len) = file(if rock { "rock.iso" } else { "plain.iso" }, &disc(rock));
        let got = sheets(&iso(&f, len).unwrap());
        let facts = &got[0].1;
        assert_eq!(fact(facts, "Volume"), "SCOURISO");
        assert_eq!(fact(facts, "System"), "LINUX");
        assert_eq!(fact(facts, "Created"), "2025-11-28 13:04");
        assert_eq!(fact(facts, "Size"), "40 KB (40,960 bytes)");
        assert_eq!(
            fact(facts, "Names"),
            if rock { "Rock Ridge" } else { "ISO 9660" }
        );
        let rows = &got[1].1;
        assert_eq!(
            rows[1..].iter().map(|r| r[0].as_str()).collect::<Vec<_>>(),
            names
        );
        assert_eq!(rows[3][1..], ["1 KB", "2025-11-28 13:04"]);
    }
    let (f, len) = file("b.iso", &[0u8; 40_960]);
    assert!(iso(&f, len).is_err());
}

#[test]
fn an_arch_package_says_what_it_is() {
    let info = "# Generated by makepkg\npkgname = zstd\npkgver = 1.5.7-2\n\
pkgdesc = Zstandard\nbuilddate = 1764335040\nsize = 2048\narch = x86_64\n\
depend = glibc\ndepend = gcc-libs\nxdata = pkgtype=pkg\n";
    let facts = pkginfo(info);
    let keys: Vec<&str> = facts.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "Name",
            "Version",
            "Architecture",
            "Summary",
            "Built",
            "Installed size",
            "Depends"
        ]
    );
    assert_eq!(facts[4].1, "2025-11-28 13:04");
    assert_eq!(facts[5].1, "2 KB (2,048 bytes)");
    assert_eq!(facts[6].1, "glibc, gcc-libs");
}

#[test]
fn a_description_wraps_between_words() {
    let long = "word ".repeat(30);
    let lines = wrap(&format!("{long}\n\nlast"));
    assert!(lines.iter().all(|l| l.chars().count() <= LINE));
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "last");
}

/// A UDF timestamp: 2025-11-28 14:04 at UTC+1, its zone in minutes.
fn udf_time() -> Vec<u8> {
    let mut t = ((1u16 << 12) | 60).to_le_bytes().to_vec();
    t.extend(2025u16.to_le_bytes());
    t.extend([11, 28, 14, 4, 0, 0, 0, 0]);
    t
}

/// A file identifier: its traits, its name as UDF packs it, its entry.
fn fid(traits: u8, name: &[u8], entry: u32) -> Vec<u8> {
    let mut f = vec![0u8; 38];
    f[..2].copy_from_slice(&257u16.to_le_bytes());
    f[18] = traits;
    f[19] = name.len() as u8;
    f[24..28].copy_from_slice(&entry.to_le_bytes());
    f.extend(name);
    f.resize(f.len().div_ceil(4) * 4, 0);
    f
}

/// A file entry, plain or extended, holding `data` itself.
fn file_entry(extended: bool, folder: bool, size: u64, data: &[u8]) -> Vec<u8> {
    let mut e = vec![0u8; 2048];
    let (tag, changed, held) = if extended {
        (266u16, 92, 208)
    } else {
        (261, 84, 168)
    };
    e[..2].copy_from_slice(&tag.to_le_bytes());
    e[27] = if folder { 4 } else { 5 };
    e[34] = 3;
    e[56..64].copy_from_slice(&size.to_le_bytes());
    e[changed..changed + 12].copy_from_slice(&udf_time());
    e[held + 4..held + 8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    e[held + 8..held + 8 + data.len()].copy_from_slice(data);
    e
}

#[test]
fn a_udf_disc_is_its_tree() {
    let s = 2048;
    let mut d = vec![0u8; 305 * s];
    for (n, id) in [(16, b"BEA01"), (17, b"NSR02"), (18, b"TEA01")] {
        d[n * s + 1..n * s + 6].copy_from_slice(id);
    }
    let put16 =
        |d: &mut Vec<u8>, at: usize, v: u16| d[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let put32 =
        |d: &mut Vec<u8>, at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put16(&mut d, 256 * s, 2);
    put32(&mut d, 256 * s + 16, 3 * 2048);
    put32(&mut d, 256 * s + 20, 257);
    put16(&mut d, 257 * s, 5);
    put32(&mut d, 257 * s + 188, 300);
    let lvd = 258 * s;
    put16(&mut d, lvd, 6);
    d[lvd + 84..lvd + 89].copy_from_slice(b"\x08DISC");
    d[lvd + 211] = 5;
    put32(&mut d, lvd + 212, 2048);
    d[lvd + 440] = 1;
    put16(&mut d, 259 * s, 8);
    put16(&mut d, 300 * s, 256);
    put32(&mut d, 300 * s + 404, 1);
    let mut root = fid(0x0a, b"", 1);
    root.extend(fid(0x02, b"\x08Docs", 2));
    root.extend(fid(0x00, b"\x08readme.txt", 3));
    let mut docs = fid(0x0a, b"", 1);
    docs.extend(fid(0x00, b"\x10\x00a", 4));
    for (n, e) in [
        (301, file_entry(false, true, root.len() as u64, &root)),
        (302, file_entry(true, true, docs.len() as u64, &docs)),
        (303, file_entry(false, false, 1234, &[])),
        (304, file_entry(false, false, 10, &[])),
    ] {
        d[n * s..(n + 1) * s].copy_from_slice(&e);
    }
    let (f, len) = file("udf.iso", &d);
    let got = sheets(&iso(&f, len).unwrap());
    assert_eq!(fact(&got[0].1, "Volume"), "DISC");
    assert_eq!(fact(&got[0].1, "File system"), "UDF");
    assert_eq!(
        got[1].1[1..],
        [
            vec!["Docs/", "", "2025-11-28 13:04"],
            vec!["Docs/a", "10 B", "2025-11-28 13:04"],
            vec!["readme.txt", "1 KB", "2025-11-28 13:04"],
        ]
    );
}
