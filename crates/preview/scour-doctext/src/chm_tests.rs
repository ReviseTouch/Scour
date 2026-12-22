use super::*;
use scour_flow::Block;

/// Bits written as LZX reads them: sixteen at a time, little-endian words,
/// each from its top bit.
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    word: u32,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, v: u32, k: u32) {
        for i in (0..k).rev() {
            self.word = (self.word << 1) | ((v >> i) & 1);
            self.n += 1;
            if self.n == 16 {
                self.out.extend((self.word as u16).to_le_bytes());
                self.word = 0;
                self.n = 0;
            }
        }
    }

    /// To the next word, as a stored block is laid: one to sixteen bits.
    fn align(&mut self) {
        let pad = 16 - self.n;
        self.put(0, pad);
    }
}

/// An LZX stream of one stored block holding `data`.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::default();
    w.put(0, 1);
    w.put(3, 3);
    w.put((data.len() >> 8) as u32, 16);
    w.put((data.len() & 0xff) as u32, 8);
    w.align();
    let mut out = w.out;
    for r in [1u32, 1, 1] {
        out.extend(r.to_le_bytes());
    }
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn encint(mut v: u64) -> Vec<u8> {
    let mut bytes = vec![(v & 0x7f) as u8];
    v >>= 7;
    while v > 0 {
        bytes.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
    bytes.reverse();
    bytes
}

/// A help file: `plain` in the uncompressed section, `packed` in the
/// compressed one, stored as one LZX block.
fn chm(plain: &[(&str, &[u8])], packed: &[(&str, &[u8])]) -> Vec<u8> {
    let mut entries: Vec<(String, u64, u64, u64)> = Vec::new();
    let mut section0: Vec<u8> = Vec::new();
    let mut put0 = |name: &str, data: &[u8], entries: &mut Vec<(String, u64, u64, u64)>| {
        entries.push((name.to_owned(), 0, section0.len() as u64, data.len() as u64));
        section0.extend(data);
    };
    for (name, data) in plain {
        put0(name, data, &mut entries);
    }
    if !packed.is_empty() {
        let mut content: Vec<u8> = Vec::new();
        for (name, data) in packed {
            entries.push((
                (*name).to_owned(),
                1,
                content.len() as u64,
                data.len() as u64,
            ));
            content.extend(*data);
        }
        let lzx = stored(&content);
        let mut control = Vec::new();
        control.extend(6u32.to_le_bytes());
        control.extend(b"LZXC");
        for v in [2u32, 2, 2, 1, 0] {
            control.extend(v.to_le_bytes());
        }
        let mut table = Vec::new();
        for v in [2u32, 1, 8, 0x28] {
            table.extend(v.to_le_bytes());
        }
        for v in [content.len() as u64, lzx.len() as u64, 0x8000, 0] {
            table.extend(v.to_le_bytes());
        }
        // The one frame's address.
        table.extend(0u64.to_le_bytes());
        put0(
            "::DataSpace/Storage/MSCompressed/ControlData",
            &control,
            &mut entries,
        );
        put0(
            "::DataSpace/Storage/MSCompressed/Transform/{7FC28940-9D31-11D0-9B27-00A0C91E9C7C}/InstanceData/ResetTable",
            &table,
            &mut entries,
        );
        put0(
            "::DataSpace/Storage/MSCompressed/Content",
            &lzx,
            &mut entries,
        );
    }
    let chunk_size = 0x1000usize;
    let mut chunk = b"PMGL".to_vec();
    chunk.extend([0u8; 16]);
    for (name, section, offset, length) in &entries {
        chunk.extend(encint(name.len() as u64));
        chunk.extend(name.as_bytes());
        chunk.extend(encint(*section));
        chunk.extend(encint(*offset));
        chunk.extend(encint(*length));
    }
    assert!(chunk.len() <= chunk_size);
    let free = (chunk_size - chunk.len()) as u32;
    chunk[4..8].copy_from_slice(&free.to_le_bytes());
    chunk.resize(chunk_size, 0);
    let mut itsp = b"ITSP".to_vec();
    for v in [
        1u32,
        0x54,
        0x0a,
        chunk_size as u32,
        2,
        1,
        u32::MAX,
        0,
        0,
        u32::MAX,
        1,
        0x0409,
    ] {
        itsp.extend(v.to_le_bytes());
    }
    itsp.resize(0x54, 0);
    let dir_len = (itsp.len() + chunk.len()) as u64;
    let mut out = b"ITSF".to_vec();
    for v in [3u32, 0x60, 1, 0, 0x0409] {
        out.extend(v.to_le_bytes());
    }
    out.resize(0x48, 0);
    out.extend(0x60u64.to_le_bytes());
    out.extend(dir_len.to_le_bytes());
    out.extend((0x60 + dir_len).to_le_bytes());
    out.extend(itsp);
    out.extend(chunk);
    out.extend(section0);
    out
}

fn system(records: &[(u16, &[u8])]) -> Vec<u8> {
    let mut out = 3u32.to_le_bytes().to_vec();
    for (code, data) in records {
        out.extend(code.to_le_bytes());
        out.extend((data.len() as u16).to_le_bytes());
        out.extend(*data);
    }
    out
}

fn words(flow: &Flow) -> Vec<String> {
    flow.blocks
        .iter()
        .filter_map(|b| match b {
            Block::Para(p) => Some(p.text()),
            Block::Picture(_) => Some("[picture]".into()),
            Block::Break => Some("---".into()),
            _ => None,
        })
        .collect()
}

const TOC: &[u8] = br#"<HTML><BODY><UL>
<LI> <OBJECT type="text/sitemap"><param name="Name" value="Second"><param name="Local" value="pages/b.htm#top"></OBJECT>
<LI> <OBJECT type="text/sitemap"><param name="Name" value="First"><param name="Local" value="ms-its:help.chm::/a.htm"></OBJECT>
</UL></BODY></HTML>"#;

#[test]
fn topics_are_read_in_the_order_the_contents_list_them() {
    let sys = system(&[
        (3, b"Yard\xFDm\0"),
        (0, b"toc.hhc\0"),
        (4, &0x041fu32.to_le_bytes()),
    ]);
    let bytes = chm(
        &[
            ("/#SYSTEM", &sys),
            ("/toc.hhc", TOC),
            ("/a.htm", b"<html><body><p>\xFEu sayfa</p></body></html>"),
            (
                "/pages/b.htm",
                b"<html><body><h1>Iki</h1><img src=\"../p.png\"></body></html>",
            ),
            (
                "/p.png",
                b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89",
            ),
        ],
        &[],
    );
    let flow = flow(&bytes).unwrap();
    assert_eq!(
        words(&flow),
        ["Yardım", "Iki", "[picture]", "---", "şu sayfa"]
    );
}

#[test]
fn compressed_topics_are_decoded_from_their_frames() {
    let sys = system(&[(2, b"a.htm\0")]);
    let bytes = chm(
        &[("/#SYSTEM", &sys)],
        &[
            ("/a.htm", b"<p>sakl\xC4\xB1</p>"),
            ("/b.htm", b"<p>yan\xC4\xB1nda</p>"),
        ],
    );
    let flow = flow(&bytes).unwrap();
    assert_eq!(words(&flow), ["saklı"]);
}

#[test]
fn without_contents_every_page_is_read_in_the_directorys_order() {
    let bytes = chm(
        &[
            ("/b.htm", b"<p>ikinci</p>"),
            ("/a.htm", b"<p>birinci</p>"),
            ("/x.css", b"p{}"),
        ],
        &[],
    );
    let flow = flow(&bytes).unwrap();
    assert_eq!(words(&flow), ["ikinci", "---", "birinci"]);
}

#[test]
fn a_link_into_the_file_is_read_past_its_store() {
    assert_eq!(
        local("mk:@MSITStore:C:\\h.chm::/x/y.htm#z"),
        Some("/x/y.htm")
    );
    assert_eq!(local("y.htm?q"), Some("y.htm"));
    assert_eq!(local("http://example.com/a.htm"), None);
}

#[test]
fn a_cut_or_foreign_file_is_refused() {
    assert!(flow(b"ITSF").is_err());
    assert!(flow(b"PK\x03\x04").is_err());
}
