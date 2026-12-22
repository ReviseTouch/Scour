//! A Windows shortcut (`.lnk`) as a flow: what it opens and with what, where
//! it starts, how its window opens, its key, and what the shortcut kept of
//! its target — times, size, the disk it was on and the machine it was made
//! on. The target's path from the link's own record of it, or else from the
//! shell's list of items that leads there.

use scour_flow::Flow;

use crate::build::Builder;
use crate::facts::{Facts, filetime};

const CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;
const RUN_AS_ADMIN: u32 = 0x2000;

pub fn flow(b: &[u8]) -> Result<Flow, String> {
    if b.len() < 76 || u32_at(b, 0) != Some(0x4c) || b[4..20] != CLSID {
        return Err("not a shortcut".into());
    }
    let flags = u32_at(b, 20).unwrap_or(0);
    let attrs = u32_at(b, 24).unwrap_or(0);
    let mut at = 76;
    let mut items_path = None;
    if flags & HAS_ID_LIST != 0 {
        let size = usize::from(u16_at(b, at).ok_or("cut short")?);
        let list = b.get(at + 2..at + 2 + size).ok_or("cut short")?;
        items_path = id_list_path(list);
        at += 2 + size;
    }
    let mut info = LinkInfo::default();
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(b, at).ok_or("cut short")? as usize;
        if let Some(block) = b.get(at..at + size) {
            info = link_info(block);
        }
        at += size.max(4);
    }
    let unicode = flags & IS_UNICODE != 0;
    let mut strings = [None, None, None, None, None];
    for (i, flag) in [
        HAS_NAME,
        HAS_RELATIVE_PATH,
        HAS_WORKING_DIR,
        HAS_ARGUMENTS,
        HAS_ICON,
    ]
    .into_iter()
    .enumerate()
    {
        if flags & flag != 0 {
            let chars = usize::from(u16_at(b, at).ok_or("cut short")?);
            let len = if unicode { chars * 2 } else { chars };
            let s = b.get(at + 2..at + 2 + len).ok_or("cut short")?;
            strings[i] = Some(if unicode { utf16(s) } else { ansi(s) });
            at += 2 + len;
        }
    }
    let [name, relative, working, arguments, icon] = strings;
    let extra = extra_data(b.get(at..).unwrap_or_default());

    let target = info
        .local
        .clone()
        .or(info.network.clone())
        .or(extra.environment.clone())
        .or(items_path)
        .or_else(|| relative.clone());
    let mut bd = Builder::default();
    let title = target
        .as_deref()
        .map(|t| t.rsplit(['\\', '/']).next().unwrap_or(t).to_owned())
        .filter(|t| !t.is_empty())
        .or_else(|| name.clone())
        .unwrap_or_else(|| "Shortcut".into());
    bd.heading(2);
    bd.words(&title, false);
    bd.end_heading();
    let kind = if attrs & 0x10 != 0 {
        "a shortcut to a folder"
    } else {
        "a shortcut to a file"
    };
    bd.caption(&format!("Windows shortcut · {kind}"));

    let mut f = Facts::default();
    f.put("Target", target.clone().unwrap_or_default());
    if let Some(env) = &extra.environment
        && Some(env) != target.as_ref()
    {
        f.put("Target, as written", env.clone());
    }
    f.put("Arguments", arguments.unwrap_or_default());
    f.put("Start in", working.unwrap_or_default());
    f.put("Comment", name.unwrap_or_default());
    f.put("Relative path", relative.unwrap_or_default());
    let index = u32_at(b, 56).map_or(0, |i| i as i32);
    f.put(
        "Icon",
        icon.or(extra.icon.clone())
            .map(|i| format!("{i}, number {index}"))
            .unwrap_or_default(),
    );
    f.put(
        "Window",
        match u32_at(b, 60).unwrap_or(1) {
            3 => "opens maximised",
            7 => "opens minimised",
            _ => "opens as it was left",
        },
    );
    f.put("Shortcut key", hotkey(u16_at(b, 64).unwrap_or(0)));
    if flags & RUN_AS_ADMIN != 0 {
        f.put("Runs", "as administrator");
    }
    if extra.installer {
        f.put(
            "Installed by",
            "an installer: it opens what the installer keeps",
        );
    }
    let size = u32_at(b, 52).unwrap_or(0);
    if size > 0 {
        f.put("Target's size", scour_extract::size(u64::from(size)));
    }
    f.put("Target created", filetime(u64_at(b, 28).unwrap_or(0)));
    f.put("Target changed", filetime(u64_at(b, 44).unwrap_or(0)));
    f.put("Target opened", filetime(u64_at(b, 36).unwrap_or(0)));
    f.put("Disk", info.volume.unwrap_or_default());
    f.put("Made on", extra.machine.unwrap_or_default());
    f.draw(&mut bd);
    Ok(bd.finish())
}

#[derive(Default)]
struct LinkInfo {
    local: Option<String>,
    network: Option<String>,
    volume: Option<String>,
}

/// Where the target was: a disk's path, or a share's, and the disk itself.
fn link_info(b: &[u8]) -> LinkInfo {
    let mut out = LinkInfo::default();
    let header = u32_at(b, 4).unwrap_or(0) as usize;
    let flags = u32_at(b, 8).unwrap_or(0);
    let off = |at: usize| u32_at(b, at).unwrap_or(0) as usize;
    let suffix = if header >= 0x24 && off(0x20) != 0 {
        b.get(off(0x20)..).map(utf16z)
    } else {
        b.get(off(0x18)..).map(ansiz)
    }
    .unwrap_or_default();
    if flags & 1 != 0 {
        let base = if header >= 0x24 && off(0x1c) != 0 {
            b.get(off(0x1c)..).map(utf16z)
        } else {
            b.get(off(0x10)..).map(ansiz)
        };
        out.local = base.map(|p| join(&p, &suffix)).filter(|p| !p.is_empty());
        if let Some(v) = b.get(off(0x0c)..) {
            out.volume = volume(v);
        }
    }
    if flags & 2 != 0
        && let Some(net) = b.get(off(0x14)..)
    {
        let name = net.get(u32_at(net, 8).unwrap_or(0) as usize..).map(ansiz);
        out.network = name.map(|n| join(&n, &suffix)).filter(|p| !p.is_empty());
    }
    out
}

fn join(base: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        base.to_owned()
    } else if base.ends_with('\\') {
        format!("{base}{suffix}")
    } else {
        format!("{base}\\{suffix}")
    }
}

/// A disk as the link saw it: its label, its kind, its serial number.
fn volume(v: &[u8]) -> Option<String> {
    let kind = match u32_at(v, 4)? {
        2 => "removable disk",
        3 => "fixed disk",
        4 => "network drive",
        5 => "optical disc",
        6 => "RAM disk",
        _ => "disk",
    };
    let serial = u32_at(v, 8)?;
    let label_at = u32_at(v, 12)? as usize;
    let label = if label_at == 0x14 {
        v.get(u32_at(v, 16)? as usize..).map(utf16z)
    } else {
        v.get(label_at..).map(ansiz)
    }
    .unwrap_or_default();
    let serial = format!("{:04X}-{:04X}", serial >> 16, serial & 0xffff);
    Some(if label.is_empty() {
        format!("a {kind}, serial {serial}")
    } else {
        format!("“{label}”, a {kind}, serial {serial}")
    })
}

#[derive(Default)]
struct Extra {
    environment: Option<String>,
    icon: Option<String>,
    machine: Option<String>,
    installer: bool,
}

/// The blocks after the strings, by their signatures.
fn extra_data(mut b: &[u8]) -> Extra {
    let mut out = Extra::default();
    for _ in 0..64 {
        let Some(size) = u32_at(b, 0).map(|s| s as usize) else {
            break;
        };
        if size < 8 || size > b.len() {
            break;
        }
        let block = &b[..size];
        match u32_at(block, 4).unwrap_or(0) {
            0xa000_0001 | 0xa000_0007 => {
                let text = block
                    .get(268..788)
                    .map(utf16z)
                    .filter(|t| !t.is_empty())
                    .or_else(|| block.get(8..268).map(ansiz));
                if u32_at(block, 4) == Some(0xa000_0001) {
                    out.environment = text;
                } else {
                    out.icon = text;
                }
            }
            0xa000_0003 => out.machine = block.get(16..32).map(ansiz).filter(|m| !m.is_empty()),
            0xa000_0006 => out.installer = true,
            _ => {}
        }
        b = &b[size..];
    }
    out
}

/// The shell's items, root to target, made a path: a computer, a disk, the
/// folders and the file by their long names.
fn id_list_path(list: &[u8]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(size) = u16_at(list, at).map(usize::from) {
        if size < 2 {
            break;
        }
        let Some(item) = list.get(at..at + size) else {
            break;
        };
        if let Some(part) = shell_item(item) {
            parts.push(part);
        }
        at += size;
    }
    let mut path = String::new();
    for p in parts {
        if p.ends_with('\\') || path.is_empty() || path.ends_with('\\') {
            path.push_str(&p);
        } else {
            path.push('\\');
            path.push_str(&p);
        }
    }
    (!path.is_empty()).then_some(path)
}

fn shell_item(item: &[u8]) -> Option<String> {
    let kind = *item.get(2)?;
    match kind {
        // A root folder by its class: only a disk's path follows it.
        0x1f => None,
        0x2f | 0x23 | 0x25 | 0x29 | 0x2a | 0x2e => {
            let d = ansiz(item.get(3..)?);
            (d.len() >= 2 && d.as_bytes()[1] == b':').then_some(d)
        }
        k if k & 0x70 == 0x30 => {
            let short = ansiz(item.get(14..)?);
            // The long name, in the extension block after the short one.
            let after = 14 + short.len() + 1;
            let after = after + (after & 1);
            let ext = item.get(after..)?;
            let long = (u32_at(ext, 4) == Some(0xbeef_0004))
                .then(|| {
                    let version = u16_at(ext, 2)?;
                    let at = match version {
                        3..=6 => 20,
                        7 => 38,
                        8 => 42,
                        _ => 46,
                    };
                    Some(utf16z(ext.get(at..)?))
                })
                .flatten()
                .filter(|l| !l.is_empty());
            Some(long.unwrap_or(short))
        }
        _ => None,
    }
}

fn hotkey(k: u16) -> String {
    let key = (k & 0xff) as u8;
    if key == 0 {
        return String::new();
    }
    let mods = k >> 8;
    let mut out = Vec::new();
    if mods & 2 != 0 {
        out.push("Ctrl".to_owned());
    }
    if mods & 4 != 0 {
        out.push("Alt".to_owned());
    }
    if mods & 1 != 0 {
        out.push("Shift".to_owned());
    }
    out.push(match key {
        0x30..=0x39 | 0x41..=0x5a => char::from(key).to_string(),
        0x70..=0x87 => format!("F{}", key - 0x6f),
        0x90 => "Num Lock".into(),
        0x91 => "Scroll Lock".into(),
        k => format!("key {k:#04x}"),
    });
    out.join("+")
}

fn ansiz(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    ansi(&b[..end])
}

fn ansi(b: &[u8]) -> String {
    String::from_utf8(b.to_vec())
        .unwrap_or_else(|_| b.iter().map(|&c| scour_extract::cp1252_char(c)).collect())
}

fn utf16z(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shortcut as Windows writes one: header, link info with a local
    /// path, a comment, arguments, a working folder, unicode strings.
    fn shortcut() -> Vec<u8> {
        let mut b = vec![0u8; 76];
        b[0] = 0x4c;
        b[4..20].copy_from_slice(&CLSID);
        let flags = HAS_LINK_INFO | HAS_NAME | HAS_WORKING_DIR | HAS_ARGUMENTS | IS_UNICODE;
        b[20..24].copy_from_slice(&flags.to_le_bytes());
        b[24..28].copy_from_slice(&0x20u32.to_le_bytes());
        b[44..52].copy_from_slice(&133_590_247_530_000_000u64.to_le_bytes());
        b[52..56].copy_from_slice(&123_456u32.to_le_bytes());
        b[60..64].copy_from_slice(&3u32.to_le_bytes());
        b[64..66].copy_from_slice(&0x0646u16.to_le_bytes());
        // Link info: header 0x1c, a volume and a base path.
        let mut info = vec![0u8; 0x1c];
        let volume = {
            let mut v = vec![0u8; 0x10];
            v[4..8].copy_from_slice(&3u32.to_le_bytes());
            v[8..12].copy_from_slice(&0x1234_abcdu32.to_le_bytes());
            v[12..16].copy_from_slice(&0x10u32.to_le_bytes());
            v.extend(b"SYSTEM\0");
            let n = v.len() as u32;
            v[0..4].copy_from_slice(&n.to_le_bytes());
            v
        };
        let vol_at = info.len();
        info.extend(&volume);
        let base_at = info.len();
        info.extend(b"C:\\Program Files\\App\\app.exe\0");
        let suffix_at = info.len();
        info.push(0);
        let len = info.len() as u32;
        info[0..4].copy_from_slice(&len.to_le_bytes());
        info[4..8].copy_from_slice(&0x1cu32.to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes());
        info[12..16].copy_from_slice(&(vol_at as u32).to_le_bytes());
        info[16..20].copy_from_slice(&(base_at as u32).to_le_bytes());
        info[24..28].copy_from_slice(&(suffix_at as u32).to_le_bytes());
        b.extend(info);
        for s in ["Uygulamayı aç", "C:\\Users\\ada", "--fast"] {
            let units: Vec<u16> = s.encode_utf16().collect();
            b.extend((units.len() as u16).to_le_bytes());
            for u in units {
                b.extend(u.to_le_bytes());
            }
        }
        b.extend(0u32.to_le_bytes());
        b
    }

    #[test]
    fn a_shortcut_is_what_it_opens_and_how() {
        let flow = flow(&shortcut()).unwrap();
        let t = flow.text();
        assert!(t.contains("app.exe"), "{t}");
        assert!(t.contains("C:\\Program Files\\App\\app.exe"), "{t}");
        assert!(t.contains("--fast"), "{t}");
        assert!(t.contains("C:\\Users\\ada"), "{t}");
        assert!(t.contains("Uygulamayı aç"), "{t}");
        assert!(t.contains("opens maximised"), "{t}");
        assert!(t.contains("Ctrl+Alt+F"), "{t}");
        assert!(
            t.contains("“SYSTEM”, a fixed disk, serial 1234-ABCD"),
            "{t}"
        );
        assert!(t.contains("2024-05-01 08:12:33 UTC"), "{t}");
        assert!(t.contains("121 KB"), "{t}");
    }

    #[test]
    fn the_shell_items_make_a_path() {
        let mut list = Vec::new();
        let mut root = vec![0x14, 0x00, 0x1f, 0x50];
        root.extend([0u8; 16]);
        list.extend(root);
        let mut disk = vec![0x19, 0x00, 0x2f];
        disk.extend(b"C:\\\0");
        disk.resize(0x19, 0);
        list.extend(disk);
        // A folder: its short name, then its long one in a 0xbeef0004 block.
        let mut folder = vec![0u8, 0, 0x31, 0];
        folder.extend([0u8; 10]);
        folder.extend(b"PROGRA~1\0");
        folder.push(0);
        let mut ext = vec![0u8; 46];
        ext[2..4].copy_from_slice(&9u16.to_le_bytes());
        ext[4..8].copy_from_slice(&0xbeef_0004u32.to_le_bytes());
        for u in "Program Files".encode_utf16() {
            ext.extend(u.to_le_bytes());
        }
        ext.extend([0, 0, 0, 0]);
        let n = ext.len() as u16;
        ext[0..2].copy_from_slice(&n.to_le_bytes());
        folder.extend(ext);
        let n = folder.len() as u16;
        folder[0..2].copy_from_slice(&n.to_le_bytes());
        list.extend(folder);
        list.extend([0, 0]);
        assert_eq!(id_list_path(&list).as_deref(), Some("C:\\Program Files"));
    }

    #[test]
    fn what_is_no_shortcut_is_refused() {
        assert!(flow(b"[InternetShortcut]\nURL=x").is_err());
    }
}
