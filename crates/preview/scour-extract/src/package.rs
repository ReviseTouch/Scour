//! What a package or a disc holds, read from its own headers: a Debian
//! package's control fields and the files it installs, an RPM's header and
//! file list, a Windows cabinet's files, a CD or DVD image's volume and
//! directories. Nothing is unpacked to disk; a Debian package's members are
//! unpacked as they are read, within a listing's bound.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use scour_flow::{Block, Flow, GridRow, Sheet};

use crate::disk::{be16, be32, be64, field, le16, le32, sized, utf16};
use crate::listing::{
    dos_time, entries, facts_sheet, grouped, read_at, row, tar_walk, unix_time, unpacked,
};

/// Rows listed at most.
const MOST_ROWS: usize = scour_flow::MOST_SHEET_ROWS;
/// A control file read at most.
const MOST_CONTROL: u64 = 256 << 10;
/// Characters in a line of a description, wrapped.
const LINE: usize = 90;

type Facts = Vec<(String, String)>;

fn book(sheets: Vec<Sheet>) -> Flow {
    Flow {
        blocks: sheets.into_iter().map(Block::Sheet).collect(),
        cut: false,
    }
    .bounded()
}

/// `text` as lines of at most `LINE` characters, broken between words.
fn wrap(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > LINE {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// A description under its name, a line to a row.
fn described(facts: &mut Facts, name: &str, lines: Vec<String>) {
    for (i, line) in lines.into_iter().enumerate() {
        let key = if i == 0 { name } else { "" };
        facts.push((key.to_owned(), line));
    }
}

/// The `size` bytes of `file` from `at`, unpacked as what packed them says.
fn member(file: &File, at: u64, size: u64) -> Result<Box<dyn Read + '_>, String> {
    let mut f = file;
    f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
    unpacked(BufReader::new(f.take(size)))
}

/// A Debian package: an `ar` archive of `debian-binary`, `control.tar.*` and
/// `data.tar.*`. Its control fields as one sheet, the files it installs as
/// another.
pub(crate) fn deb(file: &File, len: u64) -> Result<Flow, String> {
    let mut magic = [0u8; 8];
    if !read_at(file, 0, &mut magic) || &magic != b"!<arch>\n" {
        return Err("not a Debian package".into());
    }
    let mut control: Option<Vec<u8>> = None;
    let mut files = Vec::new();
    let mut cut = false;
    let mut unread = None;
    let mut at = 8u64;
    while at + 60 <= len {
        let mut h = [0u8; 60];
        if !read_at(file, at, &mut h) || &h[58..60] != b"`\n" {
            break;
        }
        let name = field(&h[..16]);
        let name = name.trim_end_matches('/');
        let size: u64 = field(&h[48..58])
            .parse()
            .map_err(|_| "a member's size is not a number")?;
        let body = at + 60;
        if name.starts_with("control.tar") {
            tar_walk(member(file, body, size)?, |e, r| {
                if e.name.trim_start_matches("./") != "control" {
                    return true;
                }
                let mut text = Vec::new();
                let _ = r.take(MOST_CONTROL).read_to_end(&mut text);
                control = Some(text);
                false
            });
        } else if name.starts_with("data.tar") {
            match member(file, body, size) {
                Ok(r) => {
                    let (_, whole) = tar_walk(r, |e, _| {
                        let name = e.name.trim_start_matches("./");
                        if name.is_empty() || name == "." {
                            return true;
                        }
                        if files.len() >= MOST_ROWS {
                            cut = true;
                            return false;
                        }
                        files.push(row(name, Some(e.size), unix_time(e.mtime), e.folder));
                        true
                    });
                    cut |= !whole;
                }
                Err(e) => unread = Some(e),
            }
        }
        at = body + size + (size & 1);
    }
    let Some(control) = control else {
        return Err("no control file".into());
    };
    let mut facts = control_fields(&String::from_utf8_lossy(&control));
    if let Some(why) = unread {
        facts.push(("Files".into(), format!("not listed: {why}")));
    }
    let mut sheets = vec![facts_sheet("Package", facts)];
    if !files.is_empty() {
        sheets.push(entries("Files".into(), files, cut));
    }
    Ok(book(sheets))
}

/// A control file's fields in its order, its description last and a line to
/// a row; `Installed-Size`, in kilobytes, as a size.
fn control_fields(text: &str) -> Facts {
    let mut facts = Facts::new();
    let mut summary = None;
    let mut more: Vec<String> = Vec::new();
    let mut in_description = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if in_description {
                more.push(if rest.trim() == "." {
                    String::new()
                } else {
                    rest.trim_end().to_owned()
                });
            } else if let Some(last) = facts.last_mut() {
                last.1.push(' ');
                last.1.push_str(rest.trim());
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            in_description = false;
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        in_description = key == "Description";
        if in_description {
            summary = Some(value.to_owned());
            continue;
        }
        let value = match key {
            "Installed-Size" => value
                .parse::<u64>()
                .map_or_else(|_| value.to_owned(), |k| sized(k * 1024)),
            _ => value.to_owned(),
        };
        facts.push((key.to_owned(), value));
    }
    if let Some(summary) = summary {
        let mut lines = vec![summary];
        lines.extend(more);
        described(&mut facts, "Description", lines);
    }
    facts
}

/// An Arch or Alpine package's `.PKGINFO`: `key = value` lines, a key that
/// repeats joined, in an order a person reads.
pub(crate) fn pkginfo(text: &str) -> Facts {
    const NAMES: &[(&str, &str)] = &[
        ("pkgname", "Name"),
        ("pkgbase", "Base"),
        ("pkgver", "Version"),
        ("arch", "Architecture"),
        ("pkgdesc", "Summary"),
        ("url", "URL"),
        ("license", "License"),
        ("group", "Groups"),
        ("packager", "Packager"),
        ("builddate", "Built"),
        ("size", "Installed size"),
        ("depend", "Depends"),
        ("optdepend", "Optional"),
        ("makedepend", "Built with"),
        ("provides", "Provides"),
        ("conflict", "Conflicts"),
        ("replaces", "Replaces"),
        ("backup", "Kept on upgrade"),
    ];
    let mut values: Vec<Vec<&str>> = vec![Vec::new(); NAMES.len()];
    for line in text.lines() {
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        if let Some(i) = NAMES.iter().position(|(k, _)| *k == key.trim()) {
            values[i].push(value.trim());
        }
    }
    NAMES
        .iter()
        .zip(values)
        .filter(|(_, v)| !v.is_empty())
        .map(|(&(key, name), v)| {
            let value = match key {
                "builddate" => v[0].parse().map_or_else(|_| v[0].to_owned(), unix_time),
                "size" => v[0].parse().map_or_else(|_| v[0].to_owned(), sized),
                "optdepend" => v.join("; "),
                _ => v.join(", "),
            };
            (name.to_owned(), value)
        })
        .collect()
}

/// An RPM header: its index of tags, and the store they point into.
struct Header {
    /// Tag, type, offset, count.
    index: Vec<[u32; 4]>,
    store: Vec<u8>,
}

impl Header {
    /// The header at `at`, and where what follows it begins.
    fn read(file: &File, at: u64, len: u64) -> Result<(Header, u64), String> {
        let mut intro = [0u8; 16];
        if !read_at(file, at, &mut intro) || intro[..3] != [0x8e, 0xad, 0xe8] {
            return Err("not an RPM header".into());
        }
        let (n, size) = (be32(&intro, 8), be32(&intro, 12));
        let end = at + 16 + n * 16 + size;
        if n > 1 << 20 || size > 256 << 20 || end > len {
            return Err("an RPM header cut short".into());
        }
        let mut b = vec![0u8; (n * 16 + size) as usize];
        if !read_at(file, at + 16, &mut b) {
            return Err("cut short".into());
        }
        let store = b.split_off((n * 16) as usize);
        let index = b
            .as_chunks::<16>()
            .0
            .iter()
            .map(|e| [0, 4, 8, 12].map(|i| be32(e, i) as u32))
            .collect();
        Ok((Header { index, store }, end))
    }

    fn find(&self, tag: u32) -> Option<(u32, usize, usize)> {
        self.index
            .iter()
            .find(|e| e[0] == tag)
            .map(|e| (e[1], e[2] as usize, e[3] as usize))
    }

    /// A tag's strings: a string's one, each of an array's.
    fn strings(&self, tag: u32) -> Vec<String> {
        let Some((kind, at, count)) = self.find(tag) else {
            return Vec::new();
        };
        let count = match kind {
            6 => 1,
            8 | 9 => count,
            _ => return Vec::new(),
        };
        let mut rest = self.store.get(at..).unwrap_or_default();
        let mut out = Vec::new();
        while out.len() < count && !rest.is_empty() {
            let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
            out.push(String::from_utf8_lossy(&rest[..end]).into_owned());
            rest = rest.get(end + 1..).unwrap_or_default();
        }
        out
    }

    fn string(&self, tag: u32) -> Option<String> {
        self.strings(tag)
            .into_iter()
            .next()
            .filter(|s| !s.is_empty())
    }

    /// A tag's numbers, whatever their width.
    fn numbers(&self, tag: u32) -> Vec<u64> {
        let Some((kind, at, count)) = self.find(tag) else {
            return Vec::new();
        };
        let width = match kind {
            1 | 2 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            _ => return Vec::new(),
        };
        let Some(b) = count
            .checked_mul(width)
            .and_then(|n| self.store.get(at..at.checked_add(n)?))
        else {
            return Vec::new();
        };
        b.chunks_exact(width)
            .map(|c| match width {
                1 => u64::from(c[0]),
                2 => be16(c, 0),
                4 => be32(c, 0),
                _ => be64(c, 0),
            })
            .collect()
    }

    fn number(&self, tag: u32) -> Option<u64> {
        self.numbers(tag).first().copied()
    }
}

/// An RPM package: a lead, a signature header, and the header that says what
/// it is and which files it installs. Its facts as one sheet, its files as
/// another.
pub(crate) fn rpm(file: &File, len: u64) -> Result<Flow, String> {
    let mut lead = [0u8; 96];
    if !read_at(file, 0, &mut lead) || lead[..4] != [0xed, 0xab, 0xee, 0xdb] {
        return Err("not an RPM package".into());
    }
    let (_, signed) = Header::read(file, 96, len)?;
    let (h, _) = Header::read(file, signed.div_ceil(8) * 8, len)?;
    let mut facts = Facts::new();
    // `(none)` is how a build that set nothing says so.
    let mut put = |key: &str, value: Option<String>| {
        if let Some(value) = value.filter(|v| v != "(none)") {
            facts.push((key.to_owned(), value));
        }
    };
    put("Name", h.string(1000));
    put(
        "Version",
        h.string(1001).map(|v| {
            let epoch = h.number(1003).map(|e| format!("{e}:")).unwrap_or_default();
            match h.string(1002) {
                Some(release) => format!("{epoch}{v}-{release}"),
                None => format!("{epoch}{v}"),
            }
        }),
    );
    put("Architecture", h.string(1022));
    put("Summary", h.string(1004));
    put("License", h.string(1014));
    put("Group", h.string(1016).filter(|g| g != "Unspecified"));
    put("URL", h.string(1020));
    put("Vendor", h.string(1011));
    put("Packager", h.string(1015));
    put("Distribution", h.string(1010));
    put("Built", h.number(1006).map(|t| unix_time(t as i64)));
    put("Build host", h.string(1007));
    put(
        "Installed size",
        h.number(5009).or_else(|| h.number(1009)).map(sized),
    );
    put("Source package", h.string(1044));
    // A source package's lead says so; it names no source package of its own.
    put(
        "Kind",
        (be16(&lead, 6) == 1).then(|| "source package".to_owned()),
    );
    let payload: Vec<String> = [h.string(1124), h.string(1125)]
        .into_iter()
        .flatten()
        .collect();
    put("Payload", (!payload.is_empty()).then(|| payload.join(", ")));
    let mut requires: Vec<String> = h
        .strings(1049)
        .into_iter()
        .filter(|r| !r.starts_with("rpmlib("))
        .collect();
    requires.dedup();
    put(
        "Requires",
        (!requires.is_empty()).then(|| requires.join(", ")),
    );

    let base = h.strings(1117);
    let names: Vec<String> = if base.is_empty() {
        h.strings(1027)
    } else {
        let dirs = h.strings(1118);
        let index = h.numbers(1116);
        base.iter()
            .enumerate()
            .map(|(i, b)| {
                let dir = index.get(i).and_then(|&d| dirs.get(d as usize));
                format!("{}{b}", dir.map_or("", String::as_str))
            })
            .collect()
    };
    put(
        "Files",
        (!names.is_empty()).then(|| grouped(names.len() as u64)),
    );
    if let Some(text) = h.string(1005) {
        described(&mut facts, "Description", wrap(&text));
    }
    let sizes = match h.numbers(5008) {
        long if !long.is_empty() => long,
        _ => h.numbers(1028),
    };
    let modes = h.numbers(1030);
    let times = h.numbers(1034);
    let rows = names
        .iter()
        .take(MOST_ROWS)
        .enumerate()
        .map(|(i, name)| {
            let folder = modes.get(i).is_some_and(|m| m & 0o170_000 == 0o040_000);
            let name = name.trim_start_matches('/');
            let name = if folder {
                format!("{name}/")
            } else {
                name.to_owned()
            };
            let when = times
                .get(i)
                .map_or_else(String::new, |&t| unix_time(t as i64));
            row(&name, sizes.get(i).copied(), when, folder)
        })
        .collect::<Vec<_>>();
    let mut sheets = vec![facts_sheet("Package", facts)];
    if !rows.is_empty() {
        sheets.push(entries("Files".into(), rows, names.len() > MOST_ROWS));
    }
    Ok(book(sheets))
}

/// A Windows cabinet: its files, each named in UTF-8 or in the code page.
pub(crate) fn cab(file: &File, len: u64) -> Result<Flow, String> {
    let mut h = [0u8; 36];
    if !read_at(file, 0, &mut h) || &h[..4] != b"MSCF" {
        return Err("not a cabinet".into());
    }
    let files_at = le32(&h, 16);
    let count = le16(&h, 28) as usize;
    if files_at >= len {
        return Err("cut short".into());
    }
    let want = (count as u64 * (16 + 257))
        .min(len - files_at)
        .min(16 << 20);
    let mut b = vec![0u8; want as usize];
    if !read_at(file, files_at, &mut b) {
        return Err("cut short".into());
    }
    let mut rows = Vec::new();
    let mut at = 0;
    for _ in 0..count.min(MOST_ROWS) {
        let Some(e) = b.get(at..at + 16) else {
            break;
        };
        let (size, date, time, attributes) = (le32(e, 0), le16(e, 10), le16(e, 12), le16(e, 14));
        let rest = &b[at + 16..];
        let Some(end) = rest.iter().position(|&c| c == 0) else {
            break;
        };
        let raw = &rest[..end];
        let name: String = if attributes & 0x80 != 0 {
            String::from_utf8_lossy(raw).into_owned()
        } else {
            raw.iter().map(|&c| crate::cp1252_char(c)).collect()
        };
        rows.push(row(
            &name.replace('\\', "/"),
            Some(size),
            dos_time(((date << 16) | time) as u32),
            false,
        ));
        at += 16 + end + 1;
    }
    if rows.is_empty() && count > 0 {
        return Err("nothing listed".into());
    }
    Ok(book(vec![entries(String::new(), rows, count > MOST_ROWS)]))
}

/// A sector of a CD or DVD.
const SECTOR: u64 = 2048;
/// Directory bytes read at most, all directories together.
const MOST_DIRECTORY: u64 = 64 << 20;

/// A CD or DVD image: its volume's facts, and its files as UDF, Rock Ridge,
/// Joliet or plain ISO 9660 name them — UDF's tree first, where a disc has
/// one: a Windows installer's ISO 9660 tree holds a note and nothing else.
pub(crate) fn iso(file: &File, len: u64) -> Result<Flow, String> {
    let mut primary: Option<Vec<u8>> = None;
    let mut joliet: Option<Vec<u8>> = None;
    let mut catalog = None;
    let mut udf = false;
    let mut d = vec![0u8; SECTOR as usize];
    for n in 16..64 {
        if !read_at(file, n * SECTOR, &mut d) {
            break;
        }
        match &d[1..6] {
            b"CD001" => match d[0] {
                0 if d[7..].starts_with(b"EL TORITO SPECIFICATION") => {
                    catalog = Some(le32(&d, 0x47))
                }
                1 if primary.is_none() => primary = Some(d.clone()),
                2 if matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") => joliet = Some(d.clone()),
                _ => {}
            },
            b"NSR02" | b"NSR03" => udf = true,
            b"BEA01" | b"TEA01" | b"BOOT2" | b"CDW02" => {}
            _ => break,
        }
    }
    let tree = udf.then(|| crate::udf::tree(file, len)).flatten();
    let Some(p) = primary else {
        if !udf {
            return Err("not a disc image".into());
        }
        let Some(tree) = tree else {
            let facts = vec![(
                "File system",
                "UDF, whose files are not read here".to_owned(),
            )];
            return Ok(book(vec![facts_sheet("Disc", facts)]));
        };
        let facts = vec![
            ("Volume", tree.volume),
            ("Size", sized(len)),
            ("File system", "UDF".to_owned()),
        ];
        let mut sheets = vec![facts_sheet("Disc", facts)];
        if !tree.rows.is_empty() {
            sheets.push(entries("Files".into(), tree.rows, tree.cut));
        }
        return Ok(book(sheets));
    };
    let mut facts = Facts::new();
    let mut put = |key: &str, value: String| {
        if !value.is_empty() {
            facts.push((key.to_owned(), value));
        }
    };
    // Joliet's name keeps its case, in sixteen characters; the primary one
    // is whole.
    let volume = Some(field(&p[40..72]))
        .filter(|v| !v.is_empty())
        .or_else(|| joliet.as_ref().map(|j| utf16(&j[40..72], true)));
    put("Volume", volume.unwrap_or_default());
    put("System", field(&p[8..40]));
    put("Publisher", field(&p[318..446]));
    put("Prepared by", field(&p[446..574]));
    put("Application", field(&p[574..702]));
    put("Created", decimal_time(&p[813..830]));
    put("Modified", decimal_time(&p[830..847]));
    put("Size", sized(le32(&p, 80) * le16(&p, 128)));
    let (root, rock) = root_of(file, &p);
    if let Some(tree) = tree.filter(|t| !t.rows.is_empty()) {
        put("Names", "UDF".to_owned());
        if let Some(at) = catalog {
            put("Boots", boots(file, at));
        }
        let files = entries("Files".into(), tree.rows, tree.cut);
        return Ok(book(vec![facts_sheet("Disc", facts), files]));
    }
    let mut walk = Walk {
        file,
        len,
        joliet: rock.is_none() && joliet.is_some(),
        rock,
        rows: Vec::new(),
        read: 0,
        cut: false,
        seen: HashSet::new(),
    };
    let names = if walk.rock.is_some() {
        "Rock Ridge"
    } else if walk.joliet {
        "Joliet"
    } else {
        "ISO 9660"
    };
    put(
        "Names",
        if udf {
            format!("{names}; its UDF tree is not read")
        } else {
            names.to_owned()
        },
    );
    if let Some(at) = catalog {
        put("Boots", boots(file, at));
    }
    let tree = if walk.joliet {
        joliet.as_deref().unwrap_or(&p)
    } else {
        &p
    };
    let (lba, size) = if walk.joliet {
        (le32(tree, 158), le32(tree, 166))
    } else {
        root
    };
    walk.directory("", lba, size, 0);
    let mut sheets = vec![facts_sheet("Disc", facts)];
    if !walk.rows.is_empty() {
        sheets.push(entries("Files".into(), walk.rows, walk.cut));
    }
    Ok(book(sheets))
}

/// The root directory of the primary volume, and the bytes Rock Ridge skips
/// in each record's system use area when its root says it is there.
fn root_of(file: &File, p: &[u8]) -> ((u64, u64), Option<usize>) {
    let root = (le32(p, 158), le32(p, 166));
    let mut first = [0u8; 256];
    if !read_at(file, root.0 * SECTOR, &mut first) {
        return (root, None);
    }
    let n = usize::from(first[0]);
    let system = first.get(34..n).unwrap_or_default();
    let mut rock = None;
    let mut at = 0;
    while at + 4 <= system.len() {
        let e = &system[at..];
        let size = usize::from(e[2]);
        if size < 4 || at + size > system.len() {
            break;
        }
        match &e[..2] {
            b"SP" if size >= 7 && e[4..6] == [0xbe, 0xef] => rock = Some(usize::from(e[6])),
            b"RR" | b"PX" | b"NM" if rock.is_none() => rock = Some(0),
            _ => {}
        }
        at += size;
    }
    (root, rock)
}

/// Which machines an El Torito catalog boots.
fn boots(file: &File, at: u64) -> String {
    let mut c = vec![0u8; SECTOR as usize];
    if !read_at(file, at * SECTOR, &mut c) || c[0] != 1 {
        return String::new();
    }
    let mut kinds: Vec<&str> = Vec::new();
    for (i, e) in c.as_chunks::<32>().0.iter().enumerate() {
        if i == 0 || matches!(e[0], 0x90 | 0x91) {
            let kind = match e[1] {
                0 => "BIOS",
                1 => "PowerPC",
                2 => "Mac",
                0xef => "UEFI",
                _ => continue,
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
    }
    kinds.join(", ")
}

/// A volume's date, as digits and its zone in quarter hours, in UTC.
fn decimal_time(b: &[u8]) -> String {
    let digits = |r: std::ops::Range<usize>| -> Option<i64> {
        std::str::from_utf8(b.get(r)?).ok()?.parse().ok()
    };
    let (Some(y), Some(m), Some(d), Some(h), Some(mi), Some(s)) = (
        digits(0..4),
        digits(4..6),
        digits(6..8),
        digits(8..10),
        digits(10..12),
        digits(12..14),
    ) else {
        return String::new();
    };
    if y == 0 || m == 0 {
        return String::new();
    }
    let zone = i64::from(b.get(16).map_or(0, |&z| z as i8));
    unix_time(civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + s - zone * 900)
}

/// A directory record's date: years from 1900, then month to second and the
/// zone, in UTC.
fn record_time(b: &[u8]) -> String {
    if b.len() < 7 || b[1] == 0 {
        return String::new();
    }
    let [y, m, d, h, mi, s] = [0, 1, 2, 3, 4, 5].map(|i| i64::from(b[i]));
    let zone = i64::from(b[6] as i8);
    unix_time(civil(1900 + y, m, d) * 86_400 + h * 3600 + mi * 60 + s - zone * 900)
}

/// Days from 1970 to a civil date (Howard Hinnant's days-from-civil).
pub(crate) fn civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A disc's directories, read depth first.
struct Walk<'a> {
    file: &'a File,
    len: u64,
    joliet: bool,
    /// Rock Ridge's names, and the bytes it skips before them.
    rock: Option<usize>,
    rows: Vec<GridRow>,
    read: u64,
    cut: bool,
    seen: HashSet<u64>,
}

impl Walk<'_> {
    fn directory(&mut self, prefix: &str, lba: u64, size: u64, depth: usize) {
        if depth > 32 || self.cut || !self.seen.insert(lba) {
            return;
        }
        let at = lba * SECTOR;
        let size = size.min(self.len.saturating_sub(at));
        if self.read + size > MOST_DIRECTORY {
            self.cut = true;
            return;
        }
        let mut b = vec![0u8; size as usize];
        if !read_at(self.file, at, &mut b) {
            return;
        }
        self.read += size;
        let mut at = 0;
        let mut pending = 0;
        while at < b.len() {
            let n = usize::from(b[at]);
            if n == 0 {
                at = (at / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            let Some(r) = b.get(at..at + n) else {
                break;
            };
            at += n;
            let Some(raw) = r.get(33..33 + usize::from(*r.get(32).unwrap_or(&0))) else {
                continue;
            };
            if raw == [0] || raw == [1] || raw.is_empty() {
                continue;
            }
            let flags = r[25];
            // A file in more than one extent: each but the last says so.
            if flags & 0x80 != 0 {
                pending += le32(r, 10);
                continue;
            }
            let size = pending + le32(r, 10);
            pending = 0;
            let folder = flags & 2 != 0;
            let path = format!("{prefix}{}", self.name(r, raw));
            if self.rows.len() >= MOST_ROWS {
                self.cut = true;
                return;
            }
            let shown = if folder {
                format!("{path}/")
            } else {
                path.clone()
            };
            self.rows
                .push(row(&shown, Some(size), record_time(&r[18..25]), folder));
            if folder {
                self.directory(&format!("{path}/"), le32(r, 2), size, depth + 1);
                if self.cut {
                    return;
                }
            }
        }
    }

    /// A record's name: Rock Ridge's when it gives one, else Joliet's or the
    /// plain one, its version and a bare dot taken off.
    fn name(&self, r: &[u8], raw: &[u8]) -> String {
        if let Some(skip) = self.rock {
            let system = 33 + raw.len() + usize::from(raw.len().is_multiple_of(2)) + skip;
            if let Some(name) = rock_name(r.get(system..).unwrap_or_default()) {
                return name;
            }
        }
        let name = if self.joliet {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_be_bytes(c))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        };
        let name = name.rsplit_once(';').map_or(name.as_str(), |(n, _)| n);
        name.strip_suffix('.').unwrap_or(name).to_owned()
    }
}

/// A Rock Ridge name, its parts joined, from a record's system use area.
fn rock_name(mut system: &[u8]) -> Option<String> {
    let mut name = Vec::new();
    let mut any = false;
    while system.len() >= 4 {
        let n = usize::from(system[2]);
        if n < 4 || n > system.len() {
            break;
        }
        let e = &system[..n];
        match &e[..2] {
            b"NM" if n >= 5 && e[4] & 0x06 == 0 => {
                name.extend_from_slice(&e[5..]);
                any = true;
            }
            b"ST" => break,
            _ => {}
        }
        system = &system[n..];
    }
    any.then(|| String::from_utf8_lossy(&name).into_owned())
}

#[cfg(test)]
mod tests;
