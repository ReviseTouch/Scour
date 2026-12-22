//! In-memory and persistent Central Directory cache for real `.zip` archives,
//! keyed by `(path, size, mtime)`. Once a `.zip` is opened, subsequent searches
//! read zero bytes from it until the archive changes on disk.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::RwLock;
use scour_core::text::{DefaultFolder, Unaccented};
use scour_core::{Kind, SourceId, kind_of};
use scour_extract::zip::{self, Entry};
use scour_grep::{Ground, open_local_file};

/// Per-archive member ceiling so zip bombs with millions of empty headers stop early.
const MAX_MEMBERS_PER_ZIP: usize = 50_000;
/// Maximum number of `.zip` directories retained in memory and on disk.
const MAX_CACHED_ZIPS: usize = 16_384;

/// A real `.zip` file known to the main index.
#[derive(Debug, Clone)]
pub struct ZipFile {
    pub source: SourceId,
    pub path: String,
    pub size: u64,
    pub mtime: i64,
}

/// Compact metadata for one file or synthesized folder inside a `.zip`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member {
    pub(crate) path_range: (u32, u32),
    pub(crate) name_off: u32,
    pub(crate) fold_range: (u32, u32),
    pub(crate) bare_range: (u32, u32),
    pub is_dir: bool,
    pub encrypted: bool,
    pub method: u16,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub local_offset: u64,
    pub mtime: i64,
    pub kind: Kind,
}

/// Arena-packed directory listing of one `.zip` archive.
#[derive(Debug)]
pub struct CachedZip {
    pub size: u64,
    pub mtime: i64,
    pub masquerade: bool,
    pub(crate) arena: Box<[u8]>,
    pub(crate) folded: Box<[u8]>,
    pub(crate) bare: Box<[u8]>,
    pub members: Box<[Member]>,
}

impl CachedZip {
    pub fn inner_path<'a>(&'a self, m: &Member) -> &'a str {
        let s = &self.arena[m.path_range.0 as usize..m.path_range.1 as usize];
        std::str::from_utf8(s).unwrap_or("")
    }

    pub fn name<'a>(&'a self, m: &Member) -> &'a str {
        let s = &self.arena[m.name_off as usize..m.path_range.1 as usize];
        std::str::from_utf8(s).unwrap_or("")
    }

    pub fn folded_name<'a>(&'a self, m: &Member) -> &'a str {
        let s = &self.folded[m.fold_range.0 as usize..m.fold_range.1 as usize];
        std::str::from_utf8(s).unwrap_or("")
    }

    pub fn bare_name<'a>(&'a self, m: &Member) -> &'a str {
        let s = &self.bare[m.bare_range.0 as usize..m.bare_range.1 as usize];
        std::str::from_utf8(s).unwrap_or("")
    }
}

/// Thread-safe Central Directory cache backed by an optional `zstd` snapshot.
#[derive(Debug, Default)]
pub struct ZipCache {
    entries: RwLock<HashMap<String, Arc<CachedZip>>>,
    backing: RwLock<Option<PathBuf>>,
    loaded: AtomicBool,
    dirty: AtomicBool,
}

impl ZipCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach a persistent snapshot file (`zip-dirs.zst`); entries load lazily on first `zip:` query.
    pub fn attach(&self, file: PathBuf) {
        *self.backing.write() = Some(file);
        self.loaded.store(false, Ordering::Release);
    }

    fn ensure_loaded(&self) {
        if self.loaded.load(Ordering::Acquire) {
            return;
        }
        let Some(file) = self.backing.read().clone() else {
            self.loaded.store(true, Ordering::Release);
            return;
        };
        let mut map = self.entries.write();
        if self.loaded.load(Ordering::Acquire) {
            return;
        }
        if let Ok(loaded) = crate::persist::load(&file) {
            for (k, v) in loaded {
                map.entry(k).or_insert_with(|| Arc::new(v));
            }
        }
        self.loaded.store(true, Ordering::Release);
    }

    /// Persist dirty directory entries atomically to disk.
    pub fn flush(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let Some(file) = self.backing.read().clone() else {
            return;
        };
        let entries = self.entries.read();
        if let Err(e) = crate::persist::save(&file, &entries) {
            self.dirty.store(true, Ordering::Release);
            scour_core::note!("scour-zipcache: could not write {}: {e}", file.display());
        }
    }

    /// Flush dirty entries and release in-memory directory arenas until the next `zip:` query.
    pub fn release_memory(&self) {
        self.flush();
        if self.backing.read().is_some() {
            let mut map = self.entries.write();
            map.clear();
            map.shrink_to_fit();
            self.loaded.store(false, Ordering::Release);
        }
    }

    pub fn clear(&self) {
        self.entries.write().clear();
        self.loaded.store(true, Ordering::Release);
        self.dirty.store(true, Ordering::Release);
        self.flush();
    }

    pub fn len(&self) -> usize {
        self.entries.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.read().is_empty()
    }

    /// Return cached directory if `(size, mtime)` still match, otherwise read once.
    pub fn get_or_load(&self, zf: &ZipFile, ground: &Ground) -> Option<Arc<CachedZip>> {
        self.ensure_loaded();
        if let Some(hit) = self
            .entries
            .read()
            .get(&zf.path)
            .filter(|c| c.size == zf.size && c.mtime == zf.mtime)
            .cloned()
        {
            return Some(hit);
        }
        let os_path = scour_core::path::to_path(&zf.path);
        if ground.is_remote(&os_path) {
            return None;
        }
        let loaded = Arc::new(read_zip_directory(&os_path, zf.size, zf.mtime)?);
        let mut map = self.entries.write();
        if map.len() >= MAX_CACHED_ZIPS
            && !map.contains_key(&zf.path)
            && let Some(victim) = map.keys().next().cloned()
        {
            map.remove(&victim);
        }
        map.insert(zf.path.clone(), Arc::clone(&loaded));
        self.dirty.store(true, Ordering::Release);
        Some(loaded)
    }

    /// Load directories for `zips`, reading uncached ones in parallel across disks.
    pub fn load_many(&self, zips: &[ZipFile], ground: &Ground) -> Vec<(ZipFile, Arc<CachedZip>)> {
        self.ensure_loaded();
        let mut out: Vec<Option<Arc<CachedZip>>> = vec![None; zips.len()];
        let mut misses = Vec::new();
        {
            let map = self.entries.read();
            for (i, zf) in zips.iter().enumerate() {
                if let Some(c) = map
                    .get(&zf.path)
                    .filter(|c| c.size == zf.size && c.mtime == zf.mtime)
                {
                    out[i] = Some(Arc::clone(c));
                } else {
                    misses.push(i);
                }
            }
        }
        if !misses.is_empty() {
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let first = scour_core::path::to_path(&zips[misses[0]].path);
            let workers = ground
                .readers_for(&first, cores)
                .clamp(1, misses.len().min(8));
            if workers <= 1 {
                for &idx in &misses {
                    out[idx] = self.get_or_load(&zips[idx], ground);
                }
            } else {
                let cursor = std::sync::atomic::AtomicUsize::new(0);
                let slots: Vec<parking_lot::Mutex<Option<Arc<CachedZip>>>> = (0..misses.len())
                    .map(|_| parking_lot::Mutex::new(None))
                    .collect();
                std::thread::scope(|s| {
                    let slots_ref = &slots;
                    let cursor_ref = &cursor;
                    let misses_ref = &misses;
                    for _ in 0..workers {
                        s.spawn(move || {
                            loop {
                                let k = cursor_ref.fetch_add(1, Ordering::Relaxed);
                                if k >= misses_ref.len() {
                                    break;
                                }
                                let got = self.get_or_load(&zips[misses_ref[k]], ground);
                                *slots_ref[k].lock() = got;
                            }
                        });
                    }
                });
                for (k, slot) in slots.into_iter().enumerate() {
                    out[misses[k]] = slot.into_inner();
                }
            }
        }
        zips.iter()
            .cloned()
            .zip(out)
            .filter_map(|(zf, c)| c.filter(|c| !c.masquerade).map(|c| (zf, c)))
            .collect()
    }
}

pub(crate) struct RawMember {
    pub inner: String,
    pub is_dir: bool,
    pub encrypted: bool,
    pub method: u16,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub local_offset: u64,
    pub mtime: i64,
}

pub(crate) fn pack_cached_zip(
    size: u64,
    mtime: i64,
    masquerade: bool,
    raw: Vec<RawMember>,
) -> CachedZip {
    let mut arena = Vec::new();
    let mut folded = Vec::new();
    let mut bare = Vec::new();
    let mut members = Vec::with_capacity(raw.len());

    for r in raw {
        let p0 = arena.len() as u32;
        arena.extend_from_slice(r.inner.as_bytes());
        let p1 = arena.len() as u32;
        let leaf = r.inner.rsplit('/').next().unwrap_or(&r.inner);
        let name_off = p1 - leaf.len() as u32;

        let f_str = DefaultFolder::of(leaf);
        let f0 = folded.len() as u32;
        folded.extend_from_slice(f_str.as_bytes());
        let f1 = folded.len() as u32;

        let b_str = Unaccented::of_folded(&f_str);
        let b0 = bare.len() as u32;
        bare.extend_from_slice(b_str.as_bytes());
        let b1 = bare.len() as u32;

        members.push(Member {
            path_range: (p0, p1),
            name_off,
            fold_range: (f0, f1),
            bare_range: (b0, b1),
            is_dir: r.is_dir,
            encrypted: r.encrypted,
            method: r.method,
            comp_size: r.comp_size,
            uncomp_size: r.uncomp_size,
            local_offset: r.local_offset,
            mtime: r.mtime,
            kind: kind_of(r.is_dir, leaf, 0),
        });
    }
    CachedZip {
        size,
        mtime,
        masquerade,
        arena: arena.into_boxed_slice(),
        folded: folded.into_boxed_slice(),
        bare: bare.into_boxed_slice(),
        members: members.into_boxed_slice(),
    }
}

fn read_zip_directory(path: &Path, expected_size: u64, zip_mtime: i64) -> Option<CachedZip> {
    let (mut file, len) = open_local_file(path, 0)?;
    let mut cd = Vec::new();
    let mut entries = Vec::new();
    let mut read_bytes = 0u64;
    if len < 22
        || !zip::load_central(&mut file, len, &mut cd, &mut read_bytes, |e| {
            entries.push(e)
        })
    {
        return Some(pack_cached_zip(expected_size, zip_mtime, true, Vec::new()));
    }
    if is_masquerading_package(&entries, &cd) {
        return Some(pack_cached_zip(expected_size, zip_mtime, true, Vec::new()));
    }
    let mut raw = Vec::new();
    let mut folders_seen = HashSet::new();
    let mut explicit_dirs = HashSet::new();

    for e in entries.into_iter().take(MAX_MEMBERS_PER_ZIP) {
        let name_bytes = e.name_in(&cd);
        let decoded = scour_core::path::from_bytes(name_bytes).replace('\\', "/");
        let is_dir = decoded.ends_with('/');
        let clean = clean_inner(&decoded)?;
        if is_noise(&clean) {
            continue;
        }
        let mtime = zip::modified_unix(e.modified).unwrap_or(zip_mtime);
        if is_dir {
            explicit_dirs.insert(clean.clone());
        }
        let mut cur = clean.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            if !parent.is_empty() {
                folders_seen.insert(parent.to_owned());
            }
            cur = parent;
        }
        raw.push(RawMember {
            inner: clean,
            is_dir,
            encrypted: e.encrypted(),
            method: e.method,
            comp_size: e.comp_size,
            uncomp_size: if is_dir { 0 } else { e.uncomp_size },
            local_offset: e.local_offset,
            mtime,
        });
    }
    let mut synth: Vec<String> = folders_seen
        .into_iter()
        .filter(|d| !explicit_dirs.contains(d))
        .collect();
    synth.sort();
    for dir in synth {
        if raw.len() >= MAX_MEMBERS_PER_ZIP {
            break;
        }
        raw.push(RawMember {
            inner: dir,
            is_dir: true,
            encrypted: false,
            method: 0,
            comp_size: 0,
            uncomp_size: 0,
            local_offset: 0,
            mtime: zip_mtime,
        });
    }
    Some(pack_cached_zip(expected_size, zip_mtime, false, raw))
}

fn clean_inner(s: &str) -> Option<String> {
    let mut parts = Vec::new();
    for seg in s.split('/') {
        match seg {
            "" | "." => {}
            ".." => return None,
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn is_noise(inner: &str) -> bool {
    inner.starts_with("__MACOSX/")
        || inner == "__MACOSX"
        || inner.split('/').any(|seg| {
            matches!(
                seg,
                ".DS_Store" | "Thumbs.db" | ".git" | "node_modules" | "target" | "__pycache__"
            )
        })
}

/// Reject `.apk`, `.docx`, `.xlsx`, `.pptx` or `.odt` renamed to `.zip`.
fn is_masquerading_package(entries: &[Entry], cd: &[u8]) -> bool {
    let has = |want: &[u8]| entries.iter().any(|e| e.name_in(cd) == want);
    (has(b"AndroidManifest.xml") && has(b"classes.dex"))
        || (has(b"[Content_Types].xml")
            && (has(b"word/document.xml")
                || has(b"xl/workbook.xml")
                || has(b"ppt/presentation.xml")))
        || (has(b"mimetype") && has(b"META-INF/manifest.xml") && has(b"content.xml"))
}
