//! High-performance streaming `zip:` + `content:` member scanner.
//!
//! 1. Checks [`Texts::kept_each`] (`scour-textcache`) first so cached PDFs,
//!    Office/ODF/UDF documents inside `.zip`s match in RAM without opening the `.zip`.
//! 2. Groups remaining members by `.zip` archive, sorted monotonically by
//!    `local_offset`, opening each `.zip` once and streaming deflate via SIMD
//!    `zlib-rs`, caching newly extracted document texts into `scour-textcache`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use flate2::Decompress;
use parking_lot::Mutex;
use scour_core::{Hit, ext_of};
use scour_extract::zip::{Entry, read_raw};
use scour_extract::{document_bytes_text, inflate_whole, reads_document};
use scour_grep::{
    Budget, Doc, DocText, Enter, Expr, Ground, Hit as GrepHit, Options, Texts, give_way,
    open_local_file,
};

const MAX_DOC_BYTES: usize = 32 << 20;

/// One pre-filtered `.zip` member candidate awaiting content verification.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub zip_path: String,
    pub hit: Hit,
    pub inner: String,
    pub encrypted: bool,
    pub method: u16,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub local_offset: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReaderKind {
    InProcessDoc,
    HandedOverDoc,
    Stream,
    Skip,
}

fn classify_member(c: &Candidate, options: &Options) -> (String, ReaderKind) {
    // What it takes in the archive is read whole, whatever it says it opens to.
    let size = c.uncomp_size.max(c.comp_size);
    if c.hit.is_dir
        || c.encrypted
        || !matches!(c.method, 0 | 8)
        || (options.max_size > 0 && size > options.max_size)
    {
        return (String::new(), ReaderKind::Skip);
    }
    let ext = ext_of(c.hit.name());
    let inner_path = Path::new(&c.inner);
    if reads_document(inner_path) {
        if size > MAX_DOC_BYTES as u64 {
            return (ext, ReaderKind::Skip);
        }
        return (ext, ReaderKind::InProcessDoc);
    }
    if let Some(fmt) = scour_formats::of(&ext) {
        if fmt.handed_over() {
            if size > MAX_DOC_BYTES as u64 {
                return (ext, ReaderKind::Skip);
            }
            return (ext, ReaderKind::HandedOverDoc);
        }
        if fmt.binary && !options.binary {
            return (ext, ReaderKind::Skip);
        }
    }
    (ext, ReaderKind::Stream)
}

fn doc_stamp(c: &Candidate) -> i64 {
    c.hit.meta.mtime.saturating_mul(1_000_000_000)
        ^ ((c.comp_size.wrapping_mul(0x9E37_79B9_7F4A_7C15)) as i64)
        ^ (c.local_offset as i64)
}

/// Scan `candidates` for `expr`, returning `(settled_prefix, matched_rows)` in
/// the exact shape `scour-engine`'s streaming content reader and grep expect.
#[allow(clippy::too_many_arguments)]
pub fn scan_candidates(
    expr: &Expr,
    options: &Options,
    ground: &Ground,
    enter: Option<Enter>,
    texts: Option<Arc<dyn Texts>>,
    budget: &Budget,
    candidates: &[Candidate],
) -> (usize, Vec<(usize, Vec<GrepHit>)>) {
    if candidates.is_empty() || budget.exhausted() {
        return (0, Vec::new());
    }

    let classified: Vec<(String, ReaderKind)> = candidates
        .iter()
        .map(|c| classify_member(c, options))
        .collect();
    let results: Vec<Mutex<Option<Vec<GrepHit>>>> =
        (0..candidates.len()).map(|_| Mutex::new(None)).collect();
    let mut unreached = vec![false; candidates.len()];

    let mut doc_indices = Vec::new();
    let mut need_io = Vec::new();
    for (idx, (_, kind)) in classified.iter().enumerate() {
        match kind {
            ReaderKind::Skip => {}
            ReaderKind::InProcessDoc | ReaderKind::HandedOverDoc if texts.is_some() => {
                doc_indices.push(idx);
            }
            _ => need_io.push(idx),
        }
    }

    if let Some(t) = texts.as_deref()
        && !doc_indices.is_empty()
    {
        let docs: Vec<Doc<'_>> = doc_indices
            .iter()
            .map(|&idx| {
                let c = &candidates[idx];
                Doc {
                    path: Path::new(&c.hit.path),
                    size: c.uncomp_size,
                    mtime: doc_stamp(c),
                    extension: &classified[idx].0,
                }
            })
            .collect();
        t.kept_each(&docs, &mut |k, kept| {
            let idx = doc_indices[k];
            match kept {
                Some(DocText::Words(words)) => {
                    if let Some(mut hits) = expr.match_words(&words, options) {
                        if options.hits_per_file > 0 {
                            hits.truncate(options.hits_per_file);
                        }
                        *results[idx].lock() = Some(hits);
                    }
                }
                Some(DocText::NoText | DocText::Broken) => {}
                None => need_io.push(idx),
            }
        });
    }

    if !need_io.is_empty() {
        let mut by_zip: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for idx in need_io {
            by_zip
                .entry(candidates[idx].zip_path.as_str())
                .or_default()
                .push(idx);
        }
        let mut groups: Vec<(&str, Vec<usize>)> = by_zip.into_iter().collect();
        for (_, list) in &mut groups {
            list.sort_unstable_by_key(|&i| candidates[i].local_offset);
        }

        let unreached_mu = Mutex::new(&mut unreached);
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let first_path = scour_core::path::to_path(groups[0].0);
        let workers = ground
            .readers_for(&first_path, cores)
            .clamp(1, groups.len().min(8));
        let next_group = AtomicUsize::new(0);

        std::thread::scope(|s| {
            for _ in 0..workers {
                let enter = enter.clone();
                let texts = texts.clone();
                let groups_ref = &groups;
                let results_ref = &results;
                let unreached_ref = &unreached_mu;
                let classified_ref = &classified;
                let next_ref = &next_group;
                s.spawn(move || {
                    let _as = match enter.as_ref().map(|f| f()) {
                        Some(Ok(guard)) => guard,
                        Some(Err(())) => return,
                        None => None,
                    };
                    if options.quiet {
                        give_way();
                    }
                    let mut worker = Worker::default();
                    loop {
                        let g = next_ref.fetch_add(1, Ordering::Relaxed);
                        if g >= groups_ref.len() {
                            break;
                        }
                        let (zip_path, ref member_idxs) = groups_ref[g];
                        worker.scan_zip_group(
                            zip_path,
                            member_idxs,
                            candidates,
                            classified_ref,
                            expr,
                            options,
                            ground,
                            texts.as_deref(),
                            budget,
                            results_ref,
                            unreached_ref,
                        );
                    }
                });
            }
        });
    }

    let settled = unreached
        .iter()
        .position(|&u| u)
        .unwrap_or(candidates.len());
    let mut out = Vec::new();
    for (idx, slot) in results.into_iter().enumerate().take(settled) {
        if let Some(found) = slot.into_inner() {
            out.push((idx, found));
        }
    }
    (settled, out)
}

struct Worker {
    inflate: Decompress,
    raw: Vec<u8>,
    scratch: Vec<u8>,
    doc_buf: Vec<u8>,
}

impl Default for Worker {
    fn default() -> Self {
        Self {
            inflate: Decompress::new(false),
            raw: Vec::new(),
            scratch: Vec::new(),
            doc_buf: Vec::new(),
        }
    }
}

impl Worker {
    #[allow(clippy::too_many_arguments)]
    fn scan_zip_group(
        &mut self,
        zip_path: &str,
        member_idxs: &[usize],
        candidates: &[Candidate],
        classified: &[(String, ReaderKind)],
        expr: &Expr,
        options: &Options,
        ground: &Ground,
        texts: Option<&dyn Texts>,
        budget: &Budget,
        results: &[Mutex<Option<Vec<GrepHit>>>],
        unreached: &Mutex<&mut Vec<bool>>,
    ) {
        if budget.exhausted() {
            let mut u = unreached.lock();
            for &idx in member_idxs {
                u[idx] = true;
            }
            return;
        }
        let os_path = scour_core::path::to_path(zip_path);
        if ground.is_remote(&os_path) {
            return;
        }
        let Some((mut file, file_len)) = open_local_file(&os_path, 0) else {
            return;
        };

        for (pos, &idx) in member_idxs.iter().enumerate() {
            let c = &candidates[idx];
            if budget.exhausted() {
                let mut u = unreached.lock();
                for &rem in &member_idxs[pos..] {
                    u[rem] = true;
                }
                return;
            }
            let entry = Entry {
                name: (0, 0),
                method: c.method,
                flags: 0,
                comp_size: c.comp_size,
                uncomp_size: c.uncomp_size,
                local_offset: c.local_offset,
                modified: 0,
            };
            let mut read_bytes = 0u64;
            if !read_raw(&mut file, file_len, &entry, &mut self.raw, &mut read_bytes) {
                continue;
            }
            budget.charge(read_bytes);
            let (ref ext, kind) = classified[idx];
            let hits = match kind {
                ReaderKind::Skip => None,
                ReaderKind::Stream => expr.match_compressed(
                    c.method,
                    &self.raw,
                    options,
                    &mut self.inflate,
                    &mut self.scratch,
                ),
                ReaderKind::InProcessDoc => {
                    if !inflate_whole(
                        &mut self.inflate,
                        c.method,
                        &self.raw,
                        c.uncomp_size,
                        &mut self.doc_buf,
                        MAX_DOC_BYTES,
                    ) {
                        continue;
                    }
                    let doc_text = match document_bytes_text(
                        Path::new(&c.inner),
                        &self.doc_buf,
                        MAX_DOC_BYTES,
                    ) {
                        Some((words, _)) => DocText::Words(words),
                        None => DocText::NoText,
                    };
                    if let Some(t) = texts {
                        let doc = Doc {
                            path: Path::new(&c.hit.path),
                            size: c.uncomp_size,
                            mtime: doc_stamp(c),
                            extension: ext,
                        };
                        t.keep(&doc, &doc_text);
                    }
                    match doc_text {
                        DocText::Words(words) => expr.match_words(&words, options),
                        _ => None,
                    }
                }
                ReaderKind::HandedOverDoc => {
                    let Some(t) = texts else {
                        continue;
                    };
                    if !inflate_whole(
                        &mut self.inflate,
                        c.method,
                        &self.raw,
                        c.uncomp_size,
                        &mut self.doc_buf,
                        MAX_DOC_BYTES,
                    ) {
                        continue;
                    }
                    let doc = Doc {
                        path: Path::new(&c.hit.path),
                        size: c.uncomp_size,
                        mtime: doc_stamp(c),
                        extension: ext,
                    };
                    match t.read(&doc, &self.doc_buf) {
                        DocText::Words(words) => expr.match_words(&words, options),
                        _ => None,
                    }
                }
            };
            if let Some(mut hits) = hits {
                if options.hits_per_file > 0 {
                    hits.truncate(options.hits_per_file);
                }
                *results[idx].lock() = Some(hits);
            }
        }
    }
}
