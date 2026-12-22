//! Compact `zstd`-compressed binary snapshot (`zip-dirs.zst`) for [`ZipCache`].

use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;

use crate::cache::{CachedZip, RawMember, pack_cached_zip};

/// 2: member times are read as the machine's wall clock, not UTC.
const MAGIC: &[u8; 5] = b"SCRZ\x02";
const ZSTD_LEVEL: i32 = 3;

const FLAG_DIR: u8 = 1;
const FLAG_ENC: u8 = 2;

pub(crate) fn save(path: &Path, map: &HashMap<String, Arc<CachedZip>>) -> io::Result<()> {
    let mut raw = Vec::with_capacity(map.len() * 128 + 16);
    raw.extend_from_slice(MAGIC);
    put_u32(&mut raw, map.len() as u32);
    for (zip_path, cached) in map {
        put_str(&mut raw, zip_path);
        put_u64(&mut raw, cached.size);
        put_i64(&mut raw, cached.mtime);
        raw.push(u8::from(cached.masquerade));
        put_u32(&mut raw, cached.members.len() as u32);
        for m in &cached.members {
            put_str(&mut raw, cached.inner_path(m));
            let flags =
                (if m.is_dir { FLAG_DIR } else { 0 }) | (if m.encrypted { FLAG_ENC } else { 0 });
            raw.push(flags);
            put_u16(&mut raw, m.method);
            put_u64(&mut raw, m.comp_size);
            put_u64(&mut raw, m.uncomp_size);
            put_u64(&mut raw, m.local_offset);
            put_i64(&mut raw, m.mtime);
        }
    }
    let level = structured_zstd::encoding::CompressionLevel::from_level(ZSTD_LEVEL);
    let packed = structured_zstd::encoding::compress_to_vec(raw.as_slice(), level);
    write_atomic(path, &packed)
}

pub(crate) fn load(path: &Path) -> io::Result<HashMap<String, CachedZip>> {
    let packed = std::fs::read(path)?;
    let mut dec = structured_zstd::decoding::StreamingDecoder::new(packed.as_slice());
    let mut buf = Vec::new();
    dec.read_to_end(&mut buf)?;
    let mut cur = &buf[..];
    if cur.len() < 9 || &cur[..5] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad zipcache header",
        ));
    }
    cur = &cur[5..];
    let count = take_u32(&mut cur)? as usize;
    let mut out = HashMap::with_capacity(count.min(16_384));
    for _ in 0..count {
        let zip_path = take_str(&mut cur)?.to_owned();
        let size = take_u64(&mut cur)?;
        let mtime = take_i64(&mut cur)?;
        let masquerade = take_u8(&mut cur)? != 0;
        let mcount = take_u32(&mut cur)? as usize;
        let mut members = Vec::with_capacity(mcount.min(50_000));
        for _ in 0..mcount {
            let inner = take_str(&mut cur)?.to_owned();
            let flags = take_u8(&mut cur)?;
            let method = take_u16(&mut cur)?;
            let comp_size = take_u64(&mut cur)?;
            let uncomp_size = take_u64(&mut cur)?;
            let local_offset = take_u64(&mut cur)?;
            let mem_mtime = take_i64(&mut cur)?;
            members.push(RawMember {
                inner,
                is_dir: flags & FLAG_DIR != 0,
                encrypted: flags & FLAG_ENC != 0,
                method,
                comp_size,
                uncomp_size,
                local_offset,
                mtime: mem_mtime,
            });
        }
        out.insert(zip_path, pack_cached_zip(size, mtime, masquerade, members));
    }
    Ok(out)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("zst.tmp");
    let mut file = open_private(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(unix)]
fn open_private(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::create(path)
}

fn put_u16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut Vec<u8>, v: u64) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put_i64(b: &mut Vec<u8>, v: i64) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put_str(b: &mut Vec<u8>, s: &str) {
    put_u32(b, s.len() as u32);
    b.extend_from_slice(s.as_bytes());
}

fn take_bytes<'a>(cur: &mut &'a [u8], n: usize) -> io::Result<&'a [u8]> {
    if cur.len() < n {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated"));
    }
    let (head, rest) = cur.split_at(n);
    *cur = rest;
    Ok(head)
}
fn take_u8(cur: &mut &[u8]) -> io::Result<u8> {
    Ok(take_bytes(cur, 1)?[0])
}
fn take_u16(cur: &mut &[u8]) -> io::Result<u16> {
    Ok(u16::from_le_bytes(take_bytes(cur, 2)?.try_into().unwrap()))
}
fn take_u32(cur: &mut &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(take_bytes(cur, 4)?.try_into().unwrap()))
}
fn take_u64(cur: &mut &[u8]) -> io::Result<u64> {
    Ok(u64::from_le_bytes(take_bytes(cur, 8)?.try_into().unwrap()))
}
fn take_i64(cur: &mut &[u8]) -> io::Result<i64> {
    Ok(i64::from_le_bytes(take_bytes(cur, 8)?.try_into().unwrap()))
}
fn take_str<'a>(cur: &mut &'a [u8]) -> io::Result<&'a str> {
    let n = take_u32(cur)? as usize;
    std::str::from_utf8(take_bytes(cur, n)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad utf8"))
}
