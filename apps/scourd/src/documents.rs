//! The documents `scour-grep` cannot read itself — PDF, legacy Office,
//! e-mail — read by `scour-extractor` processes started here, and their text
//! kept in `scour-textcache` so a second search opens none of them.

pub mod ahead;
mod crypt;
mod pool;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::RwLock;
use scour_extract::wire::Answer;
use scour_grep::{Doc, DocText, Texts};
use scour_textcache::{Kept, Key, Stats, Store};

use pool::Pool;

/// Kept when nobody said: a gigabyte of compressed text is a few hundred
/// thousand documents.
const DEFAULT_MB: u32 = 1024;
/// A document larger than this is not drawn: its text still shows.
const MOST_FLOW_BYTES: u64 = 64 << 20;
/// How often the cache is written out and its dead text weighed.
const TIDY_EVERY: Duration = Duration::from_secs(300);

static SHARED: OnceLock<Arc<Documents>> = OnceLock::new();

/// A failure is tried again when Scour itself changes, readers with it.
fn readers_version() -> u32 {
    env!("CARGO_PKG_VERSION")
        .bytes()
        .fold(2_166_136_261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16_777_619)
        })
}

pub struct Documents {
    pool: Pool,
    keep: RwLock<Option<Keep>>,
    /// Files a search took from the kept text, and files it read for it —
    /// documents, films' subtitles, databases: counted since the start, for
    /// a face to tell one search's share.
    from_kept: AtomicU64,
    read_now: AtomicU64,
}

struct Keep {
    store: Store,
    dir: PathBuf,
}

/// What the cache is and holds, for the `texts` request.
pub struct Held {
    pub on: bool,
    pub dir: String,
    pub max_mb: u32,
    pub stats: Stats,
}

impl Held {
    /// About how many megabytes would hold what is kept and what was refused
    /// for want of room: the refused text at the ratio the kept text shows,
    /// or level 19's 6.6 on documents when nothing is kept yet. Zero when
    /// nothing was refused.
    pub fn needed_mb(&self) -> u64 {
        let s = &self.stats;
        if s.refused == 0 {
            return 0;
        }
        let ratio = if s.disk > 0 && s.live > 0 {
            s.live as f64 / s.disk as f64
        } else {
            6.6
        };
        let needed = s.disk as f64 + s.refused_text as f64 / ratio;
        (needed / (1 << 20) as f64).ceil() as u64
    }
}

/// Named by an app that carries the service in its own process, as the
/// phone does: there this program is the system's, and nothing is beside it.
static NAMED: OnceLock<PathBuf> = OnceLock::new();

/// Where the extractor is when it is not beside this program; set before the
/// service starts, and only once.
pub fn name_extractor(path: PathBuf) {
    let _ = NAMED.set(path);
}

/// The extractor named, or beside this program, if it was shipped.
fn extractor() -> Option<PathBuf> {
    if let Some(path) = NAMED.get() {
        return path.is_file().then(|| path.clone());
    }
    let exe = std::env::current_exe().ok()?;
    let path = exe
        .parent()?
        .join(format!("scour-extractor{}", std::env::consts::EXE_SUFFIX));
    path.is_file().then_some(path)
}

/// How many extractors at once. A desktop keeps three quarters of its cores
/// for what is at the desk. A phone's search inside is what the person is
/// waiting on, and its four readers each hand documents over: on a
/// 2311DRK48G (4 big cores, 4 small) the 202 PDF, DOC and XLS files of its
/// storage took 50 s through one, 26 s through two, 19 s through three and
/// 16 s through four, the same 50 s of CPU each time; eight took 12 s for a
/// fifth more CPU and every core.
fn extractors(cores: usize) -> usize {
    if cfg!(target_os = "android") {
        (cores / 2).clamp(1, 4)
    } else {
        (cores / 4).clamp(1, 4)
    }
}

/// Started once; None when no extractor is installed, and documents are then
/// counted as having no reader rather than as broken.
pub fn start(settings: &scour_settings::Settings, state_dir: &Path) -> Option<Arc<Documents>> {
    let exe = extractor()?;
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let documents = Arc::new(Documents {
        pool: Pool::new(exe, extractors(cores)),
        keep: RwLock::new(None),
        from_kept: AtomicU64::new(0),
        read_now: AtomicU64::new(0),
    });
    documents.configure(settings, state_dir);
    let tidy = Arc::downgrade(&documents);
    let _ = std::thread::Builder::new()
        .name("scourd-texts".into())
        .spawn(move || {
            loop {
                std::thread::sleep(TIDY_EVERY);
                let Some(d) = tidy.upgrade() else { break };
                d.tidy();
            }
        });
    let _ = SHARED.set(Arc::clone(&documents));
    Some(documents)
}

pub fn shared() -> Option<&'static Arc<Documents>> {
    SHARED.get()
}

/// The reader as a preview asks for it.
pub fn reader() -> Option<&'static dyn scour_preview::answer::Documents> {
    SHARED.get().map(|d| &**d as _)
}

impl Documents {
    /// The cache as the settings say: off, or in a place, at a size.
    pub fn configure(&self, settings: &scour_settings::Settings, state_dir: &Path) {
        let mut keep = self.keep.write();
        if settings.texts_off {
            *keep = None;
            return;
        }
        // A place somebody picked gets a folder of the cache's own inside
        // it: the picked folder itself is never emptied or locked down.
        let dir = if settings.texts_dir.is_empty() {
            state_dir.join("texts")
        } else {
            PathBuf::from(&settings.texts_dir).join("scour-texts")
        };
        let mb = if settings.texts_max_mb == 0 {
            DEFAULT_MB
        } else {
            settings.texts_max_mb
        };
        if let Some(k) = keep.as_ref()
            && k.dir == dir
        {
            // Same place: only the size may have changed, and it is read at open.
            drop(keep);
            self.reopen(dir, mb);
            return;
        }
        drop(keep);
        self.reopen(dir, mb);
    }

    fn reopen(&self, dir: PathBuf, mb: u32) {
        let mut keep = self.keep.write();
        *keep = None;
        match Store::open(&dir, u64::from(mb) << 20) {
            Ok(store) => *keep = Some(Keep { store, dir }),
            Err(e) => scour_core::note!("scourd: documents' text will not be kept: {e}"),
        }
    }

    pub fn held(&self, settings: &scour_settings::Settings) -> Held {
        let keep = self.keep.read();
        Held {
            on: keep.is_some(),
            dir: keep
                .as_ref()
                .map(|k| k.dir.to_string_lossy().into_owned())
                .unwrap_or_default(),
            max_mb: if settings.texts_max_mb == 0 {
                DEFAULT_MB
            } else {
                settings.texts_max_mb
            },
            stats: keep.as_ref().map(|k| k.store.stats()).unwrap_or_default(),
        }
    }

    /// Documents taken from the kept text and documents read, since the start.
    pub fn taken(&self) -> (u64, u64) {
        (
            self.from_kept.load(Ordering::Relaxed),
            self.read_now.load(Ordering::Relaxed),
        )
    }

    /// The blocks opened for the searches before, let go of.
    pub fn let_go(&self) {
        if let Some(k) = self.keep.read().as_ref() {
            k.store.let_go();
        }
    }

    /// Forget every kept text.
    pub fn forget(&self) -> std::io::Result<()> {
        match self.keep.read().as_ref() {
            Some(k) => k.store.clear(),
            None => Ok(()),
        }
    }

    /// Every text taken so far written out: on the way down, so the last
    /// minutes' documents are not read again after a restart.
    pub fn flush(&self) {
        if let Some(k) = self.keep.read().as_ref()
            && let Err(e) = k.store.flush()
        {
            scour_core::note!("scourd: documents' text could not be written: {e}");
        }
    }

    fn tidy(&self) {
        if let Some(k) = self.keep.read().as_ref() {
            let _ = k.store.flush();
            // Five minutes on, the searches that opened them are over.
            k.store.let_go();
            match k.store.compact() {
                Ok(true) => {
                    scour_core::note!("scourd: documents' text written again without the dead")
                }
                Ok(false) => {}
                Err(e) => scour_core::note!("scourd: documents' text could not be compacted: {e}"),
            }
        }
    }
}

impl scour_preview::answer::Documents for Documents {
    /// The words of a legacy Office document, for a preview that has no pages
    /// to show: the in-process reader does not read these.
    fn words(&self, path: &Path) -> Option<String> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(extension.as_str(), "doc" | "xls" | "ppt") {
            return None;
        }
        if std::fs::metadata(path).ok()?.len() > MOST_FLOW_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        match self.pool.extract(&extension, &bytes)? {
            Answer::Words(words) => Some(scour_extract::composed(&words)),
            _ => None,
        }
    }

    /// A word processor's document as a preview draws it, read by an
    /// extractor; held to the model's bounds here, whatever it sent. A file
    /// with no reader, one its reader refuses, and one too large to be read
    /// whole are shown by what can be seen in them.
    fn flow(&self, path: &Path) -> Result<scour_flow::Flow, String> {
        // A file gzipped whole, `ls.1.gz`, is drawn as what is inside it.
        let inside = scour_formats::gzipped(path);
        let extension = match inside {
            Some(f) => f.ext,
            None => path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        };
        let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        let row = scour_formats::of(extension);
        if !row.is_some_and(|f| f.flows) {
            return self.seen(path, len);
        }
        let read = if len > MOST_FLOW_BYTES {
            Err("too large to draw".to_owned())
        } else {
            std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| match inside {
                    Some(_) => scour_extract::gunzip(&bytes, MOST_FLOW_BYTES),
                    None => Ok(bytes),
                })
                .and_then(|bytes| {
                    self.ask(&format!("{}{extension}", scour_extract::wire::FLOW), &bytes)
                })
        };
        match read {
            Err(_) if row.is_some_and(|f| f.binary) => self.seen(path, len),
            read => read,
        }
    }
}

impl Documents {
    /// What an extractor sees in a file: all of a small one, the two ends of
    /// a large one. A compound file's directory may be anywhere in it, so it
    /// is sent whole while it is no larger than a document may be.
    fn seen(&self, path: &Path, len: u64) -> Result<scour_flow::Flow, String> {
        use scour_extract::compound::COMPOUND;
        use scour_extract::wire::{END, SEEN};
        use std::io::{Read as _, Seek as _, SeekFrom};
        let read = || -> std::io::Result<Vec<u8>> {
            let mut file = scour_preview::open_file(path)?;
            let mut bytes = Vec::with_capacity(len.min(2 * END) as usize);
            (&mut file).take(END).read_to_end(&mut bytes)?;
            if len <= 2 * END {
                file.take(END).read_to_end(&mut bytes)?;
            } else if len <= MOST_FLOW_BYTES && bytes.starts_with(&COMPOUND) {
                file.take(MOST_FLOW_BYTES - END).read_to_end(&mut bytes)?;
            } else {
                file.seek(SeekFrom::Start(len - END))?;
                file.take(END).read_to_end(&mut bytes)?;
            }
            Ok(bytes)
        };
        let bytes = read().map_err(|e| e.to_string())?;
        self.ask(&format!("{SEEN}{len}"), &bytes)
    }

    fn ask(&self, format: &str, bytes: &[u8]) -> Result<scour_flow::Flow, String> {
        let answer = self.pool.extract(format, bytes);
        match answer.ok_or("the extractor could not be started")? {
            Answer::Flow(json) => serde_json::from_str::<scour_flow::Flow>(&json)
                .map(scour_flow::Flow::bounded)
                .map_err(|e| e.to_string()),
            Answer::Failed(why) => Err(why),
            Answer::Words(_) | Answer::NoText => Err("the extractor did not draw it".into()),
        }
    }
}

fn key_of(doc: &Doc<'_>) -> Key {
    Key {
        path: doc.path.to_string_lossy().into_owned(),
        size: doc.size,
        mtime: doc.mtime,
    }
}

fn doc_text(kept: Kept) -> DocText {
    match kept {
        Kept::Words(words) => DocText::Words(words),
        Kept::NoText => DocText::NoText,
        Kept::Failed { .. } => DocText::Broken,
    }
}

impl Texts for Documents {
    fn kept(&self, doc: &Doc<'_>) -> Option<DocText> {
        let keep = self.keep.read();
        let kept = keep.as_ref()?.store.get(&key_of(doc), readers_version())?;
        self.from_kept.fetch_add(1, Ordering::Relaxed);
        Some(doc_text(kept))
    }

    fn place(&self, path: &Path) -> Option<(u32, u32)> {
        let keep = self.keep.read();
        keep.as_ref()?.store.place(&path.to_string_lossy())
    }

    fn kept_each(&self, docs: &[Doc<'_>], each: &mut dyn FnMut(usize, Option<DocText>)) {
        let keep = self.keep.read();
        let Some(k) = keep.as_ref() else {
            (0..docs.len()).for_each(|i| each(i, None));
            return;
        };
        let keys: Vec<Key> = docs.iter().map(key_of).collect();
        k.store.get_each(&keys, readers_version(), |i, kept| {
            if kept.is_some() {
                self.from_kept.fetch_add(1, Ordering::Relaxed);
            }
            each(i, kept.map(doc_text))
        });
    }

    fn keep(&self, doc: &Doc<'_>, text: &DocText) {
        // A film's subtitles, a database's rows: read here, as `read` is.
        self.read_now.fetch_add(1, Ordering::Relaxed);
        let kept = match text {
            DocText::Words(words) => Kept::Words(words.clone()),
            DocText::NoText => Kept::NoText,
            DocText::Broken => return,
        };
        if let Some(k) = self.keep.read().as_ref()
            && crypt::may_keep(doc.path, &k.dir)
            && let Err(e) = k.store.put(&key_of(doc), &kept)
        {
            scour_core::note!("scourd: a film's subtitles could not be kept: {e}");
        }
    }

    fn read(&self, doc: &Doc<'_>, bytes: &[u8]) -> DocText {
        self.read_now.fetch_add(1, Ordering::Relaxed);
        // No reader to be had is the machine's trouble, and passes: not kept.
        let Some(answer) = self.pool.extract(doc.extension, bytes) else {
            return DocText::Broken;
        };
        let (text, kept) = match answer {
            Answer::Words(words) => {
                let words = scour_extract::composed(&words);
                (DocText::Words(words.clone()), Kept::Words(words))
            }
            Answer::NoText => (DocText::NoText, Kept::NoText),
            // A flow answers only a flow's request: here, nonsense.
            Answer::Failed(_) | Answer::Flow(_) => (
                DocText::Broken,
                Kept::Failed {
                    version: readers_version(),
                },
            ),
        };
        if let Some(k) = self.keep.read().as_ref()
            && crypt::may_keep(doc.path, &k.dir)
            && let Err(e) = k.store.put(&key_of(doc), &kept)
        {
            scour_core::note!("scourd: a document's text could not be kept: {e}");
        }
        text
    }
}
