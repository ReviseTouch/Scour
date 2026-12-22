//! One of each, written by hand.

use super::*;
use std::io::Write as _;

fn shown(b: &[u8]) -> String {
    flow(&Ends::whole(b)).unwrap().unwrap().bounded().text()
}

fn zipped(b: &[u8]) -> Vec<u8> {
    let mut w = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    w.write_all(b).unwrap();
    w.finish().unwrap()
}

#[test]
fn a_disk_image_lists_its_partitions() {
    // A map of one partition of 2048 sectors, packed with LZFSE.
    let mut map = vec![0u8; 244];
    map[..4].copy_from_slice(b"mish");
    map[16..24].copy_from_slice(&2048u64.to_be_bytes());
    map[203] = 1;
    map[204..208].copy_from_slice(&0x8000_0007u32.to_be_bytes());
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let data: String = map
        .chunks(3)
        .flat_map(|c| {
            let n = c.iter().fold(0u32, |n, &b| n << 8 | u32::from(b)) << (8 * (3 - c.len()));
            [18, 12, 6, 0].map(|s| char::from(letters[(n >> s & 63) as usize]))
        })
        .collect();
    let list = format!(
        "<plist><dict><key>blkx</key>\n<array><dict><key>Data</key><data>\n{data}\n</data><key>Name</key><string>disk image (Apple_APFS : 1)</string></dict></array></dict></plist>"
    );
    let mut b = vec![7u8; 600];
    let mut end = vec![0u8; 512];
    end[..4].copy_from_slice(b"koly");
    end[216..224].copy_from_slice(&(b.len() as u64).to_be_bytes());
    end[224..232].copy_from_slice(&(list.len() as u64).to_be_bytes());
    end[492..500].copy_from_slice(&4096u64.to_be_bytes());
    b.extend(list.as_bytes());
    b.extend(end);
    let t = shown(&b);
    assert!(
        t.contains("Size unpacked\n2.0 MB\nPacked with\nLZFSE"),
        "{t}"
    );
    assert!(t.contains("disk image (Apple_APFS : 1)\n1.0 MB"), "{t}");
}

#[test]
fn an_installer_says_what_it_installs() {
    let info = zipped(br#"<pkg-info format-version="2" identifier="com.example.app" version="3.1" install-location="/Applications">"#);
    let table = format!(
        r#"<xar><toc><creation-time>2026-01-02T03:04:05</creation-time><file id="1"><name>a.pkg</name><type>directory</type><file id="2"><data><length>{}</length><offset>0</offset><size>120</size></data><name>PackageInfo</name><type>file</type></file></file></toc></xar>"#,
        info.len()
    );
    let packed = zipped(table.as_bytes());
    let mut b = b"xar!\0\x1c\0\x01".to_vec();
    b.extend((packed.len() as u64).to_be_bytes());
    b.extend((table.len() as u64).to_be_bytes());
    b.extend([0; 4]);
    b.extend(packed);
    b.extend(info);
    let t = shown(&b);
    assert!(
        t.starts_with(
            "Mac installer\nIdentifier\ncom.example.app\nVersion\n3.1\nInstalls to\n/Applications"
        ),
        "{t}"
    );
    assert!(t.contains("a.pkg/PackageInfo\n120 B"), "{t}");
}

#[test]
fn an_electron_programs_files_are_listed() {
    let json = br#"{"files":{"src":{"files":{"main.js":{"size":2048,"offset":"0"}}},"package.json":{"size":10,"offset":"2048"}}}"#;
    let len = json.len() as u32;
    let mut b = Vec::new();
    for n in [4, len + 8, len + 4, len] {
        b.extend(n.to_le_bytes());
    }
    b.extend(json);
    let t = shown(&b);
    assert!(
        t.contains("src/main.js\n2 KB") && t.contains("Files\n2"),
        "{t}"
    );
    assert!(flow(&Ends::whole(b"\x04\0\0\0not one of these")).is_none());
}

#[test]
fn a_cpio_is_listed_to_its_end() {
    let entry = |name: &str, mode: u32, data: &[u8]| {
        let mut b = b"070701".to_vec();
        for n in [
            1,
            mode,
            0,
            0,
            1,
            0,
            data.len() as u32,
            0,
            0,
            0,
            0,
            name.len() as u32 + 1,
            0,
        ] {
            b.extend(format!("{n:08X}").bytes());
        }
        b.extend(name.bytes());
        b.push(0);
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(data);
        b.resize(b.len().next_multiple_of(4), 0);
        b
    };
    let b = [
        entry("etc", 0o040_755, b""),
        entry("etc/hosts", 0o100_644, b"local"),
        entry("init", 0o100_755, b"#!"),
        entry("TRAILER!!!", 0, b""),
    ]
    .concat();
    let t = shown(&b);
    assert!(
        t.contains("Files\n2") && t.contains("etc/hosts\n5 B\ninit\n2 B"),
        "{t}"
    );
}
