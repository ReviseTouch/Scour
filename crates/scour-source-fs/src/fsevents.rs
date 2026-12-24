//! FSEvents, read on from where the last run stopped.
//!
//! macOS writes down what changed on a volume whether anybody listens or not, so
//! a start after an hour away hears that hour instead of walking the disk again.
//! Taken only where the record can be trusted: the machine's own disk, the record
//! it was when the position was kept, and a whole walk within the last day.
//!
//! The system's thread only queues. A thread of ours looks at the paths, each
//! once however many events named it, and may wait for the engine. What is lost
//! on the way is read from the record too: see [`again`].

mod again;

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use fsevent_sys::core_foundation as cf;
use fsevent_sys::{
    FSEventStreamContext, FSEventStreamCreate, FSEventStreamEventFlags, FSEventStreamEventId,
    FSEventStreamInvalidate, FSEventStreamRef, FSEventStreamRelease, FSEventStreamStart,
    FSEventStreamStop, FSEventsGetCurrentEventId, kFSEventStreamCreateFlagFileEvents as BY_FILE,
    kFSEventStreamCreateFlagNoDefer as AT_ONCE, kFSEventStreamEventFlagEventIdsWrapped as WRAPPED,
    kFSEventStreamEventFlagHistoryDone as HISTORY_DONE,
    kFSEventStreamEventFlagItemCloned as CLONED, kFSEventStreamEventFlagItemCreated as CREATED,
    kFSEventStreamEventFlagItemRemoved as REMOVED, kFSEventStreamEventFlagItemRenamed as RENAMED,
    kFSEventStreamEventFlagKernelDropped as NEVER_SEEN, kFSEventStreamEventFlagMount as MOUNT,
    kFSEventStreamEventFlagMustScanSubDirs as LOST_TRACK,
    kFSEventStreamEventFlagUserDropped as NOT_PASSED_ON, kFSEventStreamEventIdSinceNow as NOW,
};
use scour_core::{Change, ChangeSink, ScanOptions, SourceId, WatchHandle};

use crate::consent::{Asking, Heard};
use crate::path;
use crate::rules::Rules;
use crate::scan::FsSource;
use crate::usn::{read_kept, walk_due, write_kept};
use crate::watch::{SharedRules, look};

/// `CFUUIDBytes`.
#[repr(C)]
struct Uuid {
    halves: [u8; 16],
}

#[allow(non_snake_case)]
unsafe extern "C" {
    fn FSEventsCopyUUIDForDevice(device: libc::dev_t) -> cf::CFRef;
    fn CFUUIDGetUUIDBytes(uuid: cf::CFRef) -> Uuid;
    fn FSEventStreamSetDispatchQueue(stream: FSEventStreamRef, queue: *mut c_void);
    fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
    fn dispatch_sync_f(queue: *mut c_void, info: *mut c_void, f: extern "C" fn(*mut c_void));
    fn dispatch_release(queue: *mut c_void);
}

/// How old a position is before it is written down.
const KEEP_LAG: Duration = if cfg!(test) {
    Duration::from_millis(500)
} else {
    crate::usn::KEEP_LAG
};

/// Events waiting to be looked at. Past it the system is kept waiting, and what
/// it cannot keep is read from the record.
const QUEUED: usize = if cfg!(test) { 256 } else { 16_384 };

/// Events settled together, one look a path.
const TOGETHER: usize = 4_096;

/// How long the reader waits before it sees to the position it keeps.
const REST: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });

struct Heeded {
    path: Vec<u8>,
    flags: FSEventStreamEventFlags,
    id: FSEventStreamEventId,
}

/// Where the system's thread puts what it hears.
type Ear = SyncSender<Heeded>;

extern "C" fn hear(
    _: FSEventStreamRef,
    ear: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const FSEventStreamEventFlags,
    ids: *const FSEventStreamEventId,
) {
    let paths = paths as *const *const c_char;
    for i in 0..count {
        // SAFETY: the stream was made with an `Ear` that outlives it, and hands
        // over `count` of each, the paths ending in a nul.
        let (ear, path, flags, id) = unsafe {
            (
                &*(ear as *const Ear),
                CStr::from_ptr(*paths.add(i)).to_bytes().to_vec(),
                *flags.add(i),
                *ids.add(i),
            )
        };
        // Waited with where there is no room: what the system cannot hand over
        // meanwhile it writes down, and says so.
        if ear.send(Heeded { path, flags, id }).is_err() {
            return;
        }
    }
}

extern "C" fn nothing(_: *mut c_void) {}

/// The running stream, and what its callback uses.
struct Stream {
    stream: FSEventStreamRef,
    queue: *mut c_void,
    ear: *mut Ear,
}

// SAFETY: the pointers are only used by whoever owns the `Stream`; FSEvents and
// dispatch objects may be used from any thread.
unsafe impl Send for Stream {}

impl Stream {
    fn open(roots: &[PathBuf], since: FSEventStreamEventId, ear: Ear) -> Option<Stream> {
        let texts: Vec<CString> = roots
            .iter()
            .map(|r| CString::new(r.as_os_str().as_bytes()).ok())
            .collect::<Option<_>>()?;
        // SAFETY: Core Foundation called as documented; every object made here is
        // released here or in `drop`, which also runs when the stream did not start.
        unsafe {
            let list =
                cf::CFArrayCreateMutable(cf::kCFAllocatorDefault, 0, &cf::kCFTypeArrayCallBacks);
            for text in &texts {
                let s = cf::CFStringCreateWithCString(
                    cf::kCFAllocatorDefault,
                    text.as_ptr(),
                    cf::kCFStringEncodingUTF8,
                );
                if s.is_null() {
                    cf::CFRelease(list);
                    return None;
                }
                cf::CFArrayAppendValue(list, s);
                cf::CFRelease(s);
            }
            let ear = Box::into_raw(Box::new(ear));
            let context = FSEventStreamContext {
                version: 0,
                info: ear.cast(),
                retain: None,
                release: None,
                copy_description: None,
            };
            let stream = FSEventStreamCreate(
                cf::kCFAllocatorDefault,
                hear,
                &context,
                list,
                since,
                0.1,
                BY_FILE | AT_ONCE,
            );
            cf::CFRelease(list);
            if stream.is_null() {
                drop(Box::from_raw(ear));
                return None;
            }
            let queue = dispatch_queue_create(c"scour-fsevents".as_ptr(), std::ptr::null());
            FSEventStreamSetDispatchQueue(stream, queue);
            let started = FSEventStreamStart(stream) != 0;
            let made = Stream { stream, queue, ear };
            started.then_some(made)
        }
    }
}

impl Drop for Stream {
    /// Waits until what it was handing over is taken, or nobody is there to.
    fn drop(&mut self) {
        // SAFETY: made in `open` and dropped once. After the stream is invalid and
        // the queue has run dry, nothing holds the ear.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            FSEventStreamRelease(self.stream);
            dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.ear));
        }
    }
}

/// Which record of changes these roots are in, or `None` where it cannot be read
/// on from: another disk may have been written by another machine, whose events
/// are numbered by a clock of its own.
fn record_of(roots: &[PathBuf]) -> Option<u64> {
    let own = std::fs::metadata("/System/Volumes/Data").ok()?.dev();
    let on_it = |r: &PathBuf| {
        // The root of the machine is the sealed system with the data over it.
        r == Path::new("/") || std::fs::metadata(r).is_ok_and(|m| m.dev() == own)
    };
    if roots.is_empty() || !roots.iter().all(on_it) {
        return None;
    }
    // SAFETY: a copied object, null where there is no record, released here.
    let bytes = unsafe {
        let uuid = FSEventsCopyUUIDForDevice(own as libc::dev_t);
        if uuid.is_null() {
            return None;
        }
        let bytes = CFUUIDGetUUIDBytes(uuid).halves;
        cf::CFRelease(uuid);
        bytes
    };
    let (a, b) = bytes.split_at(8);
    let half = |b: &[u8]| u64::from_ne_bytes(b.try_into().unwrap_or_default());
    Some(half(a) ^ half(b))
}

/// Where a watch is to be read on from, if it is: the position kept, in the
/// record it is one in, with a whole walk within the last day.
fn read_on_from(kept: Option<&(PathBuf, u64)>, stamp: Option<&Path>) -> Option<u64> {
    let (file, record) = kept?;
    let (of, at) = read_kept(file)?;
    let at = u64::try_from(at).ok()?;
    let is_in_it = of == *record && (1..=again::latest()).contains(&at);
    (is_in_it && !walk_due(stamp?)).then_some(at)
}

/// Watch `source` with one stream, or `None` for the ordinary watcher.
pub(crate) fn try_start(
    source: &FsSource,
    rules: &SharedRules,
    sink: &Arc<dyn ChangeSink>,
    heard: Option<&Arc<Heard>>,
) -> Option<Box<dyn WatchHandle>> {
    let (mut watching, reader, events) = listen(source, rules, sink, heard)?;
    let reading = std::thread::Builder::new()
        .name("scour-fsevents".into())
        .spawn(move || reader.run(&events));
    watching.reader = Some(reading.ok()?);
    Some(Box::new(watching))
}

/// The stream, open, and what is to read it.
fn listen(
    source: &FsSource,
    rules: &SharedRules,
    sink: &Arc<dyn ChangeSink>,
    heard: Option<&Arc<Heard>>,
) -> Option<(Watching, Reader, Receiver<Heeded>)> {
    // Events carry the resolved path; rows have the root's as it was given.
    let roots: Vec<(PathBuf, PathBuf)> = source
        .roots()
        .iter()
        .map(|r| Some((r.canonicalize().ok()?, r.clone())))
        .collect::<Option<_>>()?;
    let real: Vec<PathBuf> = roots.iter().map(|(real, _)| real.clone()).collect();
    let record = record_of(&real);
    let kept = source
        .journal_dir()
        .map(|d| d.join(format!("fsevents-{}", source.source_id().0)))
        .zip(record);
    let stamp = source.walk_stamp();
    let now = again::latest();
    let trusted = read_on_from(kept.as_ref(), stamp.as_deref());
    if trusted.is_none() {
        // Until a walk ends, the next start owes one.
        stamp.as_deref().map(std::fs::remove_file);
    }
    let (queue, events) = sync_channel(QUEUED);
    let stream = Stream::open(&real, NOW, queue)?;
    let name = scour_core::Source::describe(source).name;
    scour_core::note!(
        "scourd: {name} is watched through FSEvents{}",
        if trusted.is_some() {
            ", read on from the last run"
        } else {
            ""
        }
    );
    let reader = Reader {
        id: source.source_id(),
        real_modes: source.real_modes(),
        roots,
        rules: Arc::clone(rules),
        asking: source.asking().cloned(),
        sink: Arc::clone(sink),
        readable: record.is_some(),
        // What happened while nobody listened is in the record as a loss is.
        lost: trusted.map(|at| (at, Instant::now())),
        reading: None,
        told: HashSet::new(),
        said: false,
        stamp,
        kept,
        read_to: now,
        // Where this one began is worth keeping even if nothing ever happens.
        moved: trusted.is_none(),
        pending: None,
    };
    let watching = Watching {
        stream: Mutex::new(Some(stream)),
        reader: None,
        rules: Arc::clone(rules),
        caught_up: trusted.is_some(),
        _heard: heard.cloned(),
    };
    Some((watching, reader, events))
}

struct Reader {
    id: SourceId,
    real_modes: bool,
    /// Each root resolved, and as it was given.
    roots: Vec<(PathBuf, PathBuf)>,
    rules: SharedRules,
    asking: Option<Arc<Asking>>,
    sink: Arc<dyn ChangeSink>,
    /// Whether what it was not told of can be read from the record.
    readable: bool,
    /// The number after which changes were lost, and when they are to be read.
    lost: Option<(FSEventStreamEventId, Instant)>,
    reading: Option<again::Reading>,
    /// What was said since, and of it: the other of the two streams says it too.
    told: HashSet<(FSEventStreamEventId, FSEventStreamEventFlags)>,
    /// Whether the log has it that changes are lost here.
    said: bool,
    /// Its age is that of the last whole walk that ended; absent, one is owed.
    stamp: Option<PathBuf>,
    /// Where the position is written down, and in which record it is one.
    kept: Option<(PathBuf, u64)>,
    read_to: FSEventStreamEventId,
    /// Whether anything but our own writing moved it: the position's own file is
    /// under the watch, and writing it down would be a reason to write it again.
    moved: bool,
    /// A position and when it was reached: written once it is [`KEEP_LAG`] old,
    /// so what is on disk is never ahead of what the index has kept.
    pending: Option<(Instant, FSEventStreamEventId)>,
}

impl Reader {
    fn run(mut self, events: &Receiver<Heeded>) {
        while self.turn(events) {}
        self.leave();
    }

    /// What came, what is read besides, and how far that is. `false` once the
    /// stream is dropped, and with it the other end of the queue.
    fn turn(&mut self, events: &Receiver<Heeded>) -> bool {
        let mut heard = match events.recv_timeout(self.rest()) {
            Ok(first) => vec![first],
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => return false,
        };
        heard.extend(events.try_iter().take(TOGETHER));
        heard.retain(|h| self.is_news(h));
        self.settle(heard);
        self.read_on();
        self.read_lost();
        self.keep();
        true
    }

    /// One look a path, with everything said about it, in the order first heard.
    fn settle(&mut self, heard: Vec<Heeded>) {
        let mut order: Vec<(Vec<u8>, FSEventStreamEventFlags)> = Vec::new();
        let mut at: HashMap<Vec<u8>, usize> = HashMap::new();
        for h in heard {
            self.moved |= !self.is_own(Path::new(std::ffi::OsStr::from_bytes(&h.path)));
            match at.get(&h.path) {
                Some(&i) => order[i].1 |= h.flags,
                None => {
                    at.insert(h.path.clone(), order.len());
                    order.push((h.path, h.flags));
                }
            }
        }
        if order.is_empty() {
            return;
        }
        // Copied, not held: a `retune` must not wait for the disk.
        let rules = match self.rules.read() {
            Ok(r) => Arc::clone(&r),
            Err(p) => Arc::clone(&p.into_inner()),
        };
        for (path, flags) in order {
            self.act(&rules, Path::new(std::ffi::OsStr::from_bytes(&path)), flags);
        }
    }

    fn is_own(&self, real: &Path) -> bool {
        let dir = self.kept.as_ref().and_then(|(file, _)| file.parent());
        dir.is_some_and(|d| real.starts_with(d))
    }

    fn act(&self, rules: &Rules, real: &Path, flags: FSEventStreamEventFlags) {
        if flags & WRAPPED != 0 {
            return self.walk_everything();
        }
        let Some(native) = self.ours(real) else {
            // Lost track somewhere above a root.
            for (root, given) in &self.roots {
                if flags & LOST_TRACK != 0 && root.starts_with(real) {
                    self.walk(path::from_path(given));
                }
            }
            return;
        };
        // Not even a `stat` where the person is still being asked.
        if self.asking.as_ref().is_some_and(|a| a.holds(&native)) {
            return;
        }
        let text = path::from_path(&native);
        if flags & LOST_TRACK != 0 {
            if !rules.excludes_path(&text) || rules.may_contain_allowed(&text) {
                self.walk(text);
            }
            return;
        }
        if rules.excludes_path(&text) {
            // The rules cannot tell what a path that is gone was.
            if flags & REMOVED != 0 {
                self.sink.emit(Change::RemoveSubtree { path: text });
            }
            return;
        }
        if flags & RENAMED != 0 && is_other_case(&native) {
            self.sink.emit(Change::RemoveSubtree { path: text });
            return;
        }
        // What is made in a folder is told of by itself; what came with one is not.
        let filled = flags & (RENAMED | CLONED | MOUNT) != 0;
        let again = flags & REMOVED != 0 && (filled || flags & CREATED != 0) && native.is_dir();
        if again {
            // Removed and made again: what was in it is not in this one.
            self.sink.emit(Change::RemoveSubtree { path: text.clone() });
        }
        let walk = filled || again;
        let md = look(self.id, self.real_modes, &text, walk, self.sink.as_ref());
        crate::revisit::note(&text, self.id, self.real_modes, &self.sink, md.as_ref());
    }

    /// The path under the root as it was given, if it is under one.
    fn ours(&self, real: &Path) -> Option<PathBuf> {
        self.roots.iter().find_map(|(root, given)| {
            let rest = real.strip_prefix(root).ok()?;
            Some(if rest.as_os_str().is_empty() {
                given.clone()
            } else {
                given.join(rest)
            })
        })
    }

    fn walk(&self, path: String) {
        self.sink.emit(Change::Rescan { path });
    }

    /// What was missed is unknown, and stays owed until a whole walk ends.
    fn walk_everything(&self) {
        self.stamp.as_deref().map(std::fs::remove_file);
        for (_, given) in &self.roots {
            self.walk(path::from_path(given));
        }
    }

    fn keep(&mut self) {
        let Some((file, record)) = &self.kept else {
            return;
        };
        // How far it has come is not known until all of it has.
        if self.lost.is_some() || self.reading.is_some() {
            return;
        }
        match self.pending {
            Some((since, at)) if since.elapsed() >= KEEP_LAG => {
                write_kept(file, *record, at as i64);
                self.pending = None;
            }
            Some(_) => {}
            None if std::mem::take(&mut self.moved) => {
                self.pending = Some((Instant::now(), self.read_to));
            }
            None => {}
        }
    }
}

/// Whether the disk finds this path only by ignoring case: a file renamed from
/// `A` to `a` is announced under both, and `stat` answers for both.
fn is_other_case(at: &Path) -> bool {
    #[repr(C, packed(4))]
    struct Answer {
        length: u32,
        name: libc::attrreference_t,
        text: [u8; 1024],
    }
    let Ok(c) = CString::new(at.as_os_str().as_bytes()) else {
        return false;
    };
    let mut want = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_NAME,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    // SAFETY: plain numbers and bytes, for which zero is a value.
    let mut answer: Answer = unsafe { std::mem::zeroed() };
    // SAFETY: a path ending in a nul, a filled request, a buffer of the size given.
    let ok = unsafe {
        libc::getattrlist(
            c.as_ptr(),
            (&raw mut want).cast(),
            (&raw mut answer).cast(),
            size_of::<Answer>(),
            libc::FSOPT_NOFOLLOW,
        )
    };
    if ok != 0 {
        return false;
    }
    let text = answer.text;
    let Ok(name) = CStr::from_bytes_until_nul(&text) else {
        return false;
    };
    let (Ok(name), Some(asked)) = (name.to_str(), at.file_name().and_then(|n| n.to_str())) else {
        return false;
    };
    name != asked && name.to_lowercase() == asked.to_lowercase()
}

struct Watching {
    stream: Mutex<Option<Stream>>,
    reader: Option<JoinHandle<()>>,
    rules: SharedRules,
    caught_up: bool,
    /// Kept so the answer to a place's question reaches this watch.
    _heard: Option<Arc<Heard>>,
}

impl std::fmt::Debug for Watching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watching")
            .field("caught_up", &self.caught_up)
            .finish_non_exhaustive()
    }
}

impl WatchHandle for Watching {
    fn unwatched(&self) -> Vec<String> {
        Vec::new()
    }

    fn retune(&self, opts: &ScanOptions) {
        let fresh = Arc::new(Rules::from_options(opts));
        match self.rules.write() {
            Ok(mut held) => *held = fresh,
            Err(poisoned) => *poisoned.into_inner() = fresh,
        }
    }

    fn caught_up(&self) -> bool {
        self.caught_up
    }

    fn stop(self: Box<Self>) {
        let held = self.stream.lock().map(|mut s| s.take());
        drop(held);
        // What was heard is all told of before the next watch takes over.
        self.reader.map(JoinHandle::join);
    }
}

#[cfg(test)]
mod tests;
