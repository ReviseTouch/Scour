//! The connection to the service, on threads of its own: the window never
//! waits, and answers arrive as events. Three lanes, because `scour-ipc` is one
//! call at a time with no cancellation — interactive, background, and one for
//! `Await`, which is meant to block.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{Receiver, Sender, channel},
};

use scour_client::{Lazy, count_all, rail_facets};
use scour_proto::{Request, Response};

pub use scour_client::TYPING_CAP;

/// What the window asks for. Not boxed: one per user action, one channel hop.
#[allow(clippy::large_enum_variant)]
pub enum Ask {
    /// A search, tagged with the interaction that caused it. The tag is what
    /// makes a stale answer droppable, so the list never goes backwards.
    Search {
        generation: u64,
        query_revision: u64,
        query: String,
        sort: String,
        descending: bool,
        offset: u32,
        limit: u32,
    },
    /// The rail's kinds and the ribbon's ages. Each is counted over the query
    /// with its own term taken out; when those two strings are equal — nearly
    /// always — one request answers both, and `half` says so.
    Facets {
        query_revision: u64,
        query: String,
        half: Half,
        /// More questions about the same rows, answered by the same walk.
        with: Vec<scour_core::FacetBy>,
    },
    /// Read the query back: the runs, and what each one is. Sent beside every
    /// search, on the slow lane, since only the newest colouring is ever seen.
    Explain {
        query_revision: u64,
        query: String,
    },
    /// What a folder weighs, and which of its children weigh the most: the
    /// scope's own total, its children heaviest first, each split by age.
    Usage {
        path: String,
    },
    /// What that weight is without: the folders in it a rule keeps out.
    Missing {
        path: String,
    },
    /// What kinds the weight under a folder is in.
    Kinds {
        path: String,
    },
    /// The heaviest files under a folder.
    Biggest {
        path: String,
    },
    /// The same file, several times over, under a folder.
    Dupes {
        under: String,
        min_size: u64,
        read_budget: u64,
    },
    /// The other files of the previewed one's size, and with `read`, which
    /// hold the same bytes. Dropped once the preview has moved on.
    Copies {
        path: String,
        size: u64,
        read: bool,
    },
    /// The rail's folder tree: the folders directly inside `path` with what
    /// each holds, or with `counted`, how many files that query finds under
    /// `path` and under each folder in it. See `scour_ui::tree`.
    Tree {
        path: String,
        counted: Option<String>,
    },
    /// What the walk skips, in three groups.
    Rules,
    /// The disks, and what each is: for the panel and the question.
    Volumes,
    /// What is indexed, source by source: which disks the scope chip shows.
    Sources,
    /// An answer about a disk: `index`, `leave` or `later`.
    Disk {
        volume: String,
        what: String,
    },
    /// Wait until the index is no longer at `since`, then say so. This is what
    /// makes the list live: the window searches again and asks to wait once more.
    Await {
        since: u64,
    },
    /// How big the index is, how many sources, how many watched. Asked once.
    Status,
    /// Keep a choice: the language, the view shape, a column width. Fire and
    /// forget, and kept by the service so every face reads the same settings.
    Remember {
        change: scour_settings::Change,
    },
    /// Walk this disk's or folder's root again, now: a refresh button.
    Rescan {
        path: String,
    },
    /// A `content:` query's reading goes on, or begins again.
    Reread {
        from_start: bool,
    },
    /// Where the index is and what it holds, for the Index section.
    IndexFacts,
    /// What documents' text is kept.
    Texts,
    /// Forget every kept text.
    ForgetTexts,
    /// Build the ordered part of the index again from the rows it has.
    Reorganize,
    /// Empty the index and walk everything again.
    Reset,
    /// What can be shown of this file. The service decides what a file is: that
    /// needs its first eight kilobytes, not a guess from the name.
    Peek {
        path: String,
        /// Around this byte, or this line, rather than from the head: where a
        /// content search found something. See `Request::Preview`.
        at: Option<u64>,
        line: Option<u64>,
    },
    /// Everything known about one file, for the preview panel's fact list. Not
    /// off the row: created, read, mode and owner are in no column.
    PeekFacts {
        path: String,
    },
    /// A word processor's document as it flows, read by the service's extractor.
    Flow {
        path: String,
    },
    /// The same, for a row beside the one looked at: drawn now so it is in the
    /// service's hand when the arrows arrive. Nothing is said of the answer.
    Warm {
        path: String,
    },
    /// What a packed file holds, every entry, for the preview's folder view.
    Archive {
        path: String,
    },
    /// What the preview shows of a folder, from the index and with no file read:
    /// its heaviest folders (`slot` 0), its heaviest files (1), its newest (2).
    PeekDir {
        generation: u64,
        path: String,
        slot: u32,
        request: Request,
    },
    /// Make thumbnails for these files, if the desktop declares something that
    /// can. Asked of the service, which holds the bound — four at once on the
    /// machine, not four per face — and decides which paths may be touched.
    Thumbnails {
        files: Vec<String>,
        size: Option<u32>,
    },
    /// This desktop's own folders, asked once at start-up. Of the service, not
    /// of `scour-places`: a frontend asks, and all four get the same answer.
    Places,
    Count {
        query_revision: u64,
        query: String,
    },
    /// Something the query bar's lens wants: a count beside a choice, the
    /// values of a list, a folder's own folders, the disks. `slot` says which
    /// part of the lens it is for; a newer `generation` makes it stale.
    Lens {
        generation: u64,
        slot: u32,
        request: Request,
    },
    /// What the narrowing line under the bar shows for this query: its kinds,
    /// extensions and ages (`slot` 0), its folders under home (`slot` 1), and how
    /// many files each size band leaves (`slot` 2 to 5).
    Narrow {
        query_revision: u64,
        slot: u32,
        request: Request,
    },
    /// Read matching files for a grep pattern.
    Grep {
        generation: u64,
        append: bool,
        request: Request,
    },
    /// What the service keeps on this machine, for the status bar's panel.
    Resources,
    /// A press in that panel: empty a thing, put rows in order, restart.
    Press {
        press: crate::resources::Press,
    },
    Stop,
}

/// What comes back.
pub enum Got {
    Search {
        generation: u64,
        /// Where the page this answers begins. Carried, not remembered: a page
        /// fetch does not advance the generation, so two offsets are both current.
        offset: u32,
        /// How many rows were asked for, so a page that comes back short can
        /// be told from one that came back full.
        limit: u32,
        reply: Box<Response>,
    },
    Grep {
        generation: u64,
        append: bool,
        reply: Box<Response>,
    },
    PickedFolder {
        a: usize,
        b: usize,
        prefix: String,
        path: String,
    },
    /// A folder chosen for documents' kept text.
    TextsDir(String),
    Facets {
        query_revision: u64,
        /// Which half of this answer the window asked for. Both groups are always
        /// in the reply — asking for kinds alone samples, see `AGE_SCAN_CAP`.
        half: Half,
        reply: Box<Response>,
    },
    Count {
        query_revision: u64,
        reply: Box<Response>,
    },
    Lens {
        generation: u64,
        slot: u32,
        reply: Box<Response>,
    },
    Narrow {
        query_revision: u64,
        slot: u32,
        reply: Box<Response>,
    },
    Places(Box<Response>),
    Missing {
        path: String,
        reply: Box<Response>,
    },
    Usage {
        /// The folder this weighs, so a slow answer for a folder nobody is
        /// looking at any more can be dropped.
        path: String,
        reply: Box<Response>,
    },
    Kinds {
        path: String,
        reply: Box<Response>,
    },
    Biggest {
        path: String,
        reply: Box<Response>,
    },
    Dupes(Box<Response>),
    /// Carries the path, as `Peek` does, so an answer about a file nobody is
    /// looking at any more is dropped.
    Copies {
        path: String,
        reply: Box<Response>,
    },
    Tree {
        path: String,
        counted: Option<String>,
        reply: Box<Response>,
    },
    /// What can be shown of one file. Carries the path so an answer about a
    /// row nobody is looking at any more can be dropped.
    Peek {
        path: String,
        reply: Box<Response>,
    },
    /// One part of a folder's preview; the path drops it once another is shown.
    PeekDir {
        path: String,
        slot: u32,
        reply: Box<Response>,
    },
    /// What a packed file holds, or why it could not be read.
    Archive {
        path: String,
        outcome: Result<scour_show::flow::Flow, String>,
    },
    Thumbnails {
        asked: Vec<String>,
        reply: Box<Response>,
    },
    /// One tile's direct RGBA pixel buffer decoded off the UI thread.
    Tile {
        path: String,
        outcome: crate::tiles::TileOutcome,
    },
    Rules(Box<Response>),
    /// The disks, or that an answer about one was taken.
    Volumes(Box<Response>),
    /// What the desktop says about Scour's key, or what writing it did. Not a
    /// reply from the service: `scour-hotkey` spawns processes and answers on
    /// this same inbox, so the window has one place where work comes back.
    Key(Box<crate::hotkey::Done>),
    Status(Box<Response>),
    Awake(Box<Response>),
    Explain {
        query_revision: u64,
        reply: Box<Response>,
    },
    /// The service answered, and the answer was no. Distinct from [`Got::Down`]:
    /// a refused query leaves a perfectly good connection open.
    Refused {
        revision: ReplyRevision,
        why: String,
    },
    /// The status bar's panel: what the service keeps, or why it would not say.
    Resources(Result<Box<scour_proto::Resources>, String>),
    /// What a press in that panel came to: taken, or the service's no.
    Pressed {
        press: crate::resources::Press,
        outcome: Result<(), String>,
    },
    /// The service could not be reached, with the reason as a sentence.
    Down {
        why: String,
        from_await: bool,
    },
    /// It could, after having been down.
    Up,
    /// Nothing was listening, so one is being started; the lanes are waiting
    /// on it and the window says so.
    Starting,
    /// That attempt ended. `Some` is why nothing is listening even so.
    Started(Option<String>),
}

/// The freshness domain of a rejected request. Ordering advances a search
/// generation without changing the query revision, so the two stay apart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplyRevision {
    Search(u64),
    Query(u64),
    /// The content line's reading, by its generation.
    Grep(u64),
    /// The long poll, so a refused wait does not leave the loop unarmed.
    Await,
    /// Something a person changed or pressed: told whatever is on show.
    Press,
}

impl Ask {
    /// A change a person made, which is otherwise shown as taken.
    fn is_press(&self) -> bool {
        matches!(
            self,
            Ask::Remember { .. }
                | Ask::Disk { .. }
                | Ask::Rescan { .. }
                | Ask::ForgetTexts
                | Ask::Reorganize
                | Ask::Reset
        )
    }
}

pub struct Link {
    fast: Sender<Ask>,
    slow: Sender<Ask>,
    /// A lane of its own: `Await` sits on the socket until the index moves or
    /// the timeout runs out, and would hold every keystroke behind it.
    wait: Sender<Ask>,
    /// The preview's own: what the hand stopped on is never queued behind a
    /// count, a lens, a grep or a thumbnailer.
    peek: Sender<Ask>,
    freshness: Freshness,
}

/// The newest work the UI can still use. Visible to every lane, so a request
/// queued behind a slow call is discarded before it reaches the service.
#[derive(Clone, Default)]
struct Freshness {
    search: Arc<AtomicU64>,
    query: Arc<AtomicU64>,
    lens: Arc<AtomicU64>,
    grep: Arc<AtomicU64>,
    /// The folder the preview shows: a walk asked for one the hand has left
    /// is not run.
    peek: Arc<AtomicU64>,
    /// The file the preview shows: what is still queued for one the arrows
    /// have left is not asked at all — a drawing per file passed over held
    /// the one the hand stopped on behind them.
    peek_path: Arc<std::sync::Mutex<String>>,
    /// Bumped whenever any lane loses its connection so sibling lanes drop
    /// dead keep-alive sockets before their next call.
    epoch: Arc<AtomicU64>,
}

impl Freshness {
    fn note(&self, ask: &Ask) {
        match ask {
            Ask::Search {
                generation,
                query_revision,
                ..
            } => {
                self.search.fetch_max(*generation, Ordering::Release);
                self.query.fetch_max(*query_revision, Ordering::Release);
            }
            // Everything carrying a revision, not only the search: `Explain`
            // goes out a moment before its search, and would look stale.
            Ask::Explain { query_revision, .. }
            | Ask::Facets { query_revision, .. }
            | Ask::Count { query_revision, .. }
            | Ask::Narrow { query_revision, .. } => {
                self.query.fetch_max(*query_revision, Ordering::Release);
            }
            Ask::Lens { generation, .. } => {
                self.lens.fetch_max(*generation, Ordering::Release);
            }
            Ask::Grep { generation, .. } => {
                self.grep.fetch_max(*generation, Ordering::Release);
            }
            Ask::PeekDir { generation, .. } => {
                self.peek.fetch_max(*generation, Ordering::Release);
            }
            Ask::Peek { path, .. }
            | Ask::PeekFacts { path }
            | Ask::Flow { path }
            | Ask::Archive { path } => {
                path.clone_into(&mut self.peek_path.lock().unwrap_or_else(|p| p.into_inner()));
            }
            _ => {}
        }
    }

    fn accepts(&self, ask: &Ask) -> bool {
        match ask {
            Ask::Search { generation, .. } => *generation == self.search.load(Ordering::Acquire),
            Ask::Facets { query_revision, .. }
            | Ask::Count { query_revision, .. }
            | Ask::Narrow { query_revision, .. }
            | Ask::Explain { query_revision, .. } => {
                *query_revision == self.query.load(Ordering::Acquire)
            }
            Ask::Lens { generation, .. } => *generation == self.lens.load(Ordering::Acquire),
            Ask::Grep { generation, .. } => *generation == self.grep.load(Ordering::Acquire),
            Ask::PeekDir { generation, .. } => *generation == self.peek.load(Ordering::Acquire),
            Ask::Peek { path, .. }
            | Ask::PeekFacts { path }
            | Ask::Flow { path }
            | Ask::Archive { path }
            | Ask::Copies { path, .. } => {
                *path == *self.peek_path.lock().unwrap_or_else(|p| p.into_inner())
            }
            // Asked once and never superseded.
            Ask::Places
            | Ask::Rules
            | Ask::Volumes
            | Ask::Sources
            | Ask::Disk { .. }
            | Ask::Status
            | Ask::Await { .. }
            | Ask::Remember { .. }
            | Ask::Rescan { .. }
            | Ask::Reread { .. }
            | Ask::IndexFacts
            | Ask::Texts
            | Ask::ForgetTexts
            | Ask::Reorganize
            | Ask::Reset
            | Ask::Resources
            | Ask::Press { .. }
            | Ask::Usage { .. }
            | Ask::Missing { .. }
            | Ask::Kinds { .. }
            | Ask::Biggest { .. }
            | Ask::Thumbnails { .. }
            | Ask::Warm { .. }
            | Ask::Dupes { .. }
            | Ask::Tree { .. } => true,
            Ask::Stop => true,
        }
    }
}

impl Link {
    /// Start the two lanes. `sink` is called from the worker threads.
    /// `log` is where a service this window starts writes its output.
    pub fn start(
        addr: String,
        log: std::path::PathBuf,
        sink: impl Fn(Got) + Send + Clone + 'static,
    ) -> Link {
        let (fast_tx, fast_rx) = channel::<Ask>();
        let (slow_tx, slow_rx) = channel::<Ask>();
        let freshness = Freshness::default();

        let (wait_tx, wait_rx) = channel::<Ask>();
        let (peek_tx, peek_rx) = channel::<Ask>();
        // On a thread of its own, because the lanes below block inside `boot`
        // and the line has to reach the window before they do.
        if scour_launch::wanted() && !scour_ipc::is_running(&addr) {
            let (addr, log, sink) = (addr.clone(), log.clone(), sink.clone());
            std::thread::spawn(move || {
                sink(Got::Starting);
                let outcome = boot(&addr, &log);
                sink(Got::Started(outcome.reason().map(str::to_string)));
            });
        }
        spawn_lane(
            addr.clone(),
            log.clone(),
            fast_rx,
            sink.clone(),
            freshness.clone(),
            true,
        );
        spawn_lane(
            addr.clone(),
            log.clone(),
            slow_rx,
            sink.clone(),
            freshness.clone(),
            false,
        );
        spawn_lane(
            addr.clone(),
            log.clone(),
            peek_rx,
            sink.clone(),
            freshness.clone(),
            false,
        );
        spawn_lane(addr, log, wait_rx, sink, freshness.clone(), false);
        Link {
            fast: fast_tx,
            slow: slow_tx,
            wait: wait_tx,
            peek: peek_tx,
            freshness,
        }
    }

    pub fn send(&self, ask: Ask) {
        // Published before enqueueing, so a worker can skip an older queued
        // request before the new one has reached it.
        self.freshness.note(&ask);
        let lane = match &ask {
            Ask::Await { .. } => &self.wait,
            Ask::Peek { .. }
            | Ask::PeekFacts { .. }
            | Ask::Flow { .. }
            | Ask::Archive { .. }
            | Ask::PeekDir { .. } => &self.peek,
            // Never the fast lane: it coalesces to the newest queued request,
            // which swallows anything asked once. All of these are cheap.
            Ask::Facets { .. }
            | Ask::Count { .. }
            | Ask::Places
            | Ask::Rules
            | Ask::Volumes
            | Ask::Sources
            | Ask::Disk { .. }
            | Ask::Status
            | Ask::Remember { .. }
            | Ask::Rescan { .. }
            | Ask::Reread { .. }
            | Ask::IndexFacts
            | Ask::Texts
            | Ask::ForgetTexts
            | Ask::Reorganize
            | Ask::Reset
            | Ask::Resources
            | Ask::Press { .. }
            | Ask::Usage { .. }
            | Ask::Missing { .. }
            | Ask::Kinds { .. }
            | Ask::Biggest { .. }
            | Ask::Dupes { .. }
            // A comparison may read gigabytes; nothing may queue behind it.
            | Ask::Copies { .. }
            | Ask::Tree { .. }
            // Several processes decoding video; nothing may queue behind it.
            | Ask::Thumbnails { .. }
            // Drawn for later, behind what is asked for now.
            | Ask::Warm { .. }
            | Ask::Lens { .. }
            | Ask::Narrow { .. }
            | Ask::Grep { .. }
            | Ask::Explain { .. } => &self.slow,
            _ => &self.fast,
        };
        // A closed channel means the lane died; the `Down` event says so.
        let _ = lane.send(ask);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.fast.send(Ask::Stop);
        let _ = self.slow.send(Ask::Stop);
        let _ = self.wait.send(Ask::Stop);
        let _ = self.peek.send(Ask::Stop);
    }
}

/// Which part of the sidebar a facet question is for. The rail and the ribbon
/// are each counted without the term they set, so pressing a bar moves the
/// filter rather than emptying the chart; equal strings mean `Both`, one walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Both,
    Kinds,
    Ages,
}

impl Half {
    pub fn kinds(self) -> bool {
        self != Half::Ages
    }
    pub fn ages(self) -> bool {
        self != Half::Kinds
    }
}

/// Which kind of answer a request is going to produce.
#[derive(Clone, Copy)]
enum Lane {
    Search,
    Facets,
    Count,
    /// This desktop's folders, asked once and never superseded.
    Places,
    /// The query read back, for the colouring.
    Explain,
    /// What a folder weighs.
    Usage,
    /// What that weight is without.
    Missing,
    /// What kinds are under it.
    Kinds,
    /// The heaviest files under it.
    Biggest,
    /// The same file, several times over.
    Dupes,
    /// The other files of one file's size.
    Copies,
    /// A folder of the rail's tree listed or counted.
    Tree,
    /// Pictures the desktop has been asked to make.
    Thumbnails,
    /// What can be shown of one file.
    Peek,
    /// Every entry a packed file holds.
    Archive,
    /// A folder's preview, in parts.
    PeekDir,
    /// A drawing asked for ahead of the hand: its answer is the service's to keep.
    Warm,
    /// The exclusion rules.
    Rules,
    /// The disks, and answers about them.
    Volumes,
    /// What the service is holding.
    Status,
    /// The long poll that keeps the list live.
    Await,
    /// The query bar's lens.
    Lens,
    /// The narrowing line under the bar.
    Narrow,
    /// Reading matching files for a grep pattern.
    Grep,
    /// What the service keeps on this machine.
    Resources,
    /// A press in the status bar's panel.
    Press(crate::resources::Press),
}

pub use scour_client::boot;

/// One lane: connect, serve, reconnect when the service comes back.
fn spawn_lane(
    addr: String,
    log: std::path::PathBuf,
    rx: Receiver<Ask>,
    sink: impl Fn(Got) + Send + 'static,
    freshness: Freshness,
    coalesce: bool,
) {
    std::thread::spawn(move || {
        let mut conn = Lazy::new(addr.as_str(), log.as_path());
        let mut seen_epoch = 0u64;
        for first in &rx {
            let ask = if coalesce {
                newest_queued(first, &rx)
            } else {
                first
            };
            let ask = match ask {
                Ask::Stop => break,
                other => other,
            };
            if !freshness.accepts(&ask) {
                continue;
            }
            let now_epoch = freshness.epoch.load(Ordering::Acquire);
            if seen_epoch != now_epoch {
                if conn.client().is_some() {
                    conn.lost();
                }
                seen_epoch = now_epoch;
            }
            let pre_open = conn.client().is_some();
            // Reconnect lazily: the window only cares when it has something to ask.
            // A second try inside `open`, because the first failure is what
            // starts a service; it blocks until one is listening or gone.
            match conn.open() {
                Ok(true) => {
                    seen_epoch = freshness.epoch.load(Ordering::Acquire);
                    sink(Got::Up);
                }
                Ok(false) => {}
                Err(down) => {
                    seen_epoch = freshness.epoch.fetch_add(1, Ordering::AcqRel) + 1;
                    let from_await = matches!(ask, Ask::Await { .. });
                    if down.first || from_await {
                        sink(Got::Down {
                            why: down.why,
                            from_await,
                        });
                    }
                    continue;
                }
            }
            // Connecting can outlast a key interval, so recheck freshness at the
            // last point before the call.
            if !freshness.accepts(&ask) {
                continue;
            }
            if conn.client().is_none() {
                continue;
            }
            // Taken before the match consumes the request: an answer for a folder
            // nobody is looking at any more is dropped rather than drawn.
            let pressed = ask.is_press();
            let weighed = match &ask {
                Ask::Usage { path }
                | Ask::Missing { path }
                | Ask::Kinds { path }
                | Ask::Biggest { path }
                | Ask::Peek { path, .. }
                | Ask::PeekFacts { path }
                | Ask::Flow { path }
                | Ask::Archive { path }
                | Ask::PeekDir { path, .. }
                | Ask::Copies { path, .. }
                | Ask::Tree { path, .. } => path.clone(),
                _ => String::new(),
            };
            let counted = match &ask {
                Ask::Tree { counted, .. } => counted.clone(),
                _ => None,
            };
            // Taken before the match consumes the request, as `weighed` is.
            let half = match ask {
                Ask::Facets { half, .. } => half,
                _ => Half::Both,
            };
            let slot = match ask {
                Ask::Lens { slot, .. } | Ask::Narrow { slot, .. } | Ask::PeekDir { slot, .. } => {
                    slot
                }
                _ => 0,
            };
            let grep_append = matches!(ask, Ask::Grep { append: true, .. });
            let thumb_asked = match &ask {
                Ask::Thumbnails { files, .. } => files.clone(),
                _ => Vec::new(),
            };
            let (revision, request, facets) = match ask {
                Ask::Search {
                    generation,
                    query_revision: _,
                    query,
                    sort,
                    descending,
                    offset,
                    limit,
                } => (
                    generation,
                    Request::Search {
                        query,
                        sort: sort_of(&sort),
                        descending,
                        page: scour_core::Page {
                            offset,
                            limit,
                            // How many matches the walk counts before it stops.
                            // At 100,000 `ra` visits 1,208,951 rows (23.1 ms);
                            // at a thousand, 35,743 (0.9 ms). The meter says
                            // `1000+` until the exact count arrives.
                            count_cap: TYPING_CAP,
                        },
                    },
                    Lane::Search,
                ),
                Ask::Facets {
                    query_revision,
                    query,
                    half: _,
                    with,
                } => {
                    let mut request = rail_facets(query);
                    if let Request::Facets { by, .. } = &mut request {
                        by.extend(with);
                    }
                    (query_revision, request, Lane::Facets)
                }
                Ask::Explain {
                    query_revision,
                    query,
                } => (
                    query_revision,
                    Request::Explain {
                        query,
                        cursor: None,
                    },
                    Lane::Explain,
                ),
                Ask::Remember { change } => (0, Request::SetSettings { change }, Lane::Places),
                Ask::Rescan { path } => (0, Request::Rescan { path: Some(path) }, Lane::Places),
                Ask::Reread { from_start } => (0, Request::Reread { from_start }, Lane::Places),
                Ask::IndexFacts => (0, Request::Stats {}, Lane::Places),
                Ask::Texts => (0, Request::Texts {}, Lane::Places),
                Ask::ForgetTexts => (0, Request::ForgetTexts {}, Lane::Places),
                Ask::Reorganize => (
                    0,
                    Request::Maintain {
                        level: scour_core::Maintenance::Rebuild,
                    },
                    Lane::Places,
                ),
                Ask::Reset => (0, Request::Reset {}, Lane::Places),
                Ask::Resources => (0, Request::Resources {}, Lane::Resources),
                Ask::Press { press } => (0, press.request(), Lane::Press(press)),
                Ask::Usage { ref path } => (
                    0,
                    Request::Usage {
                        path: path.clone(),
                        // Enough children that the heaviest handful is honest,
                        // few enough that ten thousand of them fit a screen.
                        top: 24,
                        query: String::new(),
                    },
                    Lane::Usage,
                ),
                Ask::Missing { ref path } => {
                    (0, Request::Coverage { path: path.clone() }, Lane::Missing)
                }
                Ask::Kinds { ref path } => (
                    0,
                    Request::Facets {
                        query: under(path),
                        // The age is asked for and thrown away: a kind count
                        // alone is capped at 200,000 rows, and rows are stored
                        // newest first, so a cap is a prefix and not a sample.
                        // Asking for a distribution too lifts the cap.
                        by: vec![
                            scour_core::FacetBy::Kind,
                            scour_core::FacetBy::Age {
                                edges: scour_ui::bar_edges(),
                            },
                        ],
                    },
                    Lane::Kinds,
                ),
                Ask::Biggest { ref path } => (
                    0,
                    Request::Search {
                        // `file:` and not `!is:dir`: sorted by size a folder is
                        // ordered by what is under it, not by its own size.
                        query: match under(path).as_str() {
                            "" => "file:".to_owned(),
                            scope => format!("{scope} file:"),
                        },
                        sort: scour_core::SortKey::Size,
                        descending: true,
                        page: scour_core::Page {
                            // As many as the report names, and no more.
                            offset: 0,
                            limit: 6,
                            // Nothing here reads the total, and counting is the
                            // one cost proportional to how many match.
                            count_cap: 1,
                        },
                    },
                    Lane::Biggest,
                ),
                Ask::Dupes {
                    ref under,
                    min_size,
                    read_budget,
                } => (
                    0,
                    Request::Duplicates {
                        under: under.clone(),
                        min_size,
                        read_budget,
                        top: 40,
                    },
                    Lane::Dupes,
                ),
                Ask::Copies { path, size, read } => {
                    (0, Request::Copies { path, size, read }, Lane::Copies)
                }
                Ask::Tree {
                    ref path,
                    counted: None,
                } => (
                    0,
                    Request::Search {
                        query: scour_ui::tree::listing(path),
                        sort: scour_core::SortKey::Name,
                        descending: false,
                        page: scour_core::Page {
                            offset: 0,
                            // More folders than anyone reads in one place;
                            // the service's own limit holds it too.
                            limit: 5_000,
                            count_cap: 5_001,
                        },
                    },
                    Lane::Tree,
                ),
                Ask::Tree {
                    ref path,
                    counted: Some(ref q),
                } => (
                    0,
                    Request::Usage {
                        path: path.clone(),
                        top: 5_000,
                        query: q.clone(),
                    },
                    Lane::Tree,
                ),
                Ask::Thumbnails { files, size } => {
                    (0, Request::Thumbnails { files, size }, Lane::Thumbnails)
                }
                Ask::Peek { path, at, line } => {
                    (0, Request::Preview { path, at, line }, Lane::Peek)
                }
                Ask::PeekFacts { path } => (0, Request::Stat { path }, Lane::Peek),
                Ask::Flow { path } => (
                    0,
                    Request::Flow {
                        path,
                        archive: false,
                    },
                    Lane::Peek,
                ),
                Ask::Warm { path } => (
                    0,
                    Request::Flow {
                        path,
                        archive: false,
                    },
                    Lane::Warm,
                ),
                Ask::Archive { path } => (
                    0,
                    Request::Flow {
                        path,
                        archive: true,
                    },
                    Lane::Archive,
                ),
                Ask::PeekDir { request, .. } => (0, request, Lane::PeekDir),
                Ask::Rules => (0, Request::Rules {}, Lane::Rules),
                Ask::Volumes => (0, Request::Volumes {}, Lane::Volumes),
                Ask::Sources => (0, Request::Sources {}, Lane::Volumes),
                Ask::Disk { volume, what } => (
                    0,
                    match what.as_str() {
                        "later" => Request::Postpone { volume },
                        how => Request::Choose {
                            volume,
                            index: how == "index",
                        },
                    },
                    Lane::Volumes,
                ),
                Ask::Status => (0, Request::Status {}, Lane::Status),
                Ask::Await { since } => (
                    0,
                    Request::Await {
                        since,
                        // Long enough that an idle window is nearly silent, short
                        // enough that a service restarted underneath is noticed.
                        timeout_ms: 30_000,
                    },
                    Lane::Await,
                ),
                Ask::Places => (0, Request::Places {}, Lane::Places),
                Ask::Count {
                    query_revision,
                    query,
                } => (query_revision, count_all(query), Lane::Count),
                Ask::Lens {
                    generation,
                    request,
                    ..
                } => (generation, request, Lane::Lens),
                Ask::Narrow {
                    query_revision,
                    request,
                    ..
                } => (query_revision, request, Lane::Narrow),
                Ask::Grep {
                    generation,
                    request,
                    ..
                } => (generation, request, Lane::Grep),
                Ask::Stop => break,
            };
            // The page this request asked for, read back off the request so the
            // answer can say where it goes. See `Got::Search`.

            let is_preview = matches!(request, Request::Preview { .. });
            let is_flow = matches!(request, Request::Flow { archive: false, .. });
            let (offset, limit) = match &request {
                Request::Search { page, .. } => (page.offset, page.limit),
                _ => (0, 0),
            };
            let mut outcome = match conn.client() {
                Some(c) => c.call(request.clone()),
                None => continue,
            };
            if pre_open
                && matches!(
                    outcome,
                    Err(scour_core::Error::Unreachable { .. } | scour_core::Error::Io { .. })
                )
            {
                conn.lost();
                if let Ok(up) = conn.open() {
                    seen_epoch = freshness.epoch.load(Ordering::Acquire);
                    if up {
                        sink(Got::Up);
                    }
                    if let Some(c) = conn.client() {
                        outcome = c.call(request);
                    }
                }
            }
            match outcome {
                Ok(reply) => {
                    let reply = Box::new(reply);
                    sink(match facets {
                        Lane::Facets => Got::Facets {
                            query_revision: revision,
                            half,
                            reply,
                        },
                        Lane::Count => Got::Count {
                            query_revision: revision,
                            reply,
                        },
                        Lane::Lens => Got::Lens {
                            generation: revision,
                            slot,
                            reply,
                        },
                        Lane::Narrow => Got::Narrow {
                            query_revision: revision,
                            slot,
                            reply,
                        },
                        Lane::Grep => Got::Grep {
                            generation: revision,
                            append: grep_append,
                            reply,
                        },
                        Lane::Search => Got::Search {
                            generation: revision,
                            offset,
                            limit,
                            reply,
                        },
                        Lane::Places => Got::Places(reply),
                        Lane::Usage => Got::Usage {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::Missing => Got::Missing {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::Kinds => Got::Kinds {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::Biggest => Got::Biggest {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::Dupes => Got::Dupes(reply),
                        Lane::Copies => Got::Copies {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::Tree => Got::Tree {
                            path: weighed.clone(),
                            counted: counted.clone(),
                            reply,
                        },
                        Lane::Peek => Got::Peek {
                            path: weighed.clone(),
                            reply,
                        },
                        Lane::PeekDir => Got::PeekDir {
                            path: weighed.clone(),
                            slot,
                            reply,
                        },
                        Lane::Archive => Got::Archive {
                            path: weighed.clone(),
                            outcome: match *reply {
                                Response::Flow(flow) => Ok(flow),
                                _ => Err(String::new()),
                            },
                        },
                        // Kept by the service; taken above.
                        Lane::Warm => continue,
                        Lane::Thumbnails => Got::Thumbnails {
                            asked: thumb_asked,
                            reply,
                        },
                        Lane::Rules => Got::Rules(reply),
                        Lane::Volumes => Got::Volumes(reply),
                        Lane::Status => Got::Status(reply),
                        Lane::Resources => Got::Resources(match *reply {
                            Response::Resources(r) => Ok(Box::new(r)),
                            other => Err(format!("unexpected reply {other:?}")),
                        }),
                        Lane::Press(press) => Got::Pressed {
                            press,
                            outcome: Ok(()),
                        },
                        Lane::Await => Got::Awake(reply),
                        Lane::Explain => Got::Explain {
                            query_revision: revision,
                            reply,
                        },
                    });
                }
                Err(e) => {
                    // A transport error means the connection is gone; anything
                    // else is the service saying no, with the connection fine.
                    if matches!(
                        e,
                        scour_core::Error::Unreachable { .. } | scour_core::Error::Io { .. }
                    ) {
                        conn.lost();
                        seen_epoch = freshness.epoch.fetch_add(1, Ordering::AcqRel) + 1;
                        sink(Got::Down {
                            why: e.to_string(),
                            from_await: matches!(facets, Lane::Await),
                        });
                    } else if let Lane::Press(press) = facets {
                        sink(Got::Pressed {
                            press,
                            outcome: Err(e.to_string()),
                        });
                    } else if matches!(facets, Lane::Resources) {
                        sink(Got::Resources(Err(e.to_string())));
                    } else if matches!(facets, Lane::Archive) {
                        sink(Got::Archive {
                            path: weighed,
                            outcome: Err(e.to_string()),
                        });
                    } else if matches!(
                        facets,
                        Lane::Lens | Lane::Narrow | Lane::PeekDir | Lane::Warm
                    ) {
                        // A choice whose count was refused keeps no number, and
                        // a drawing asked ahead is not missed; nothing is said.
                    } else if matches!(facets, Lane::Thumbnails) {
                        sink(Got::Thumbnails {
                            asked: thumb_asked,
                            reply: Box::new(Response::Thumbnails(
                                scour_show::thumbs::Made::default(),
                            )),
                        });
                    } else if matches!(facets, Lane::Peek) && is_preview {
                        sink(Got::Peek {
                            path: weighed,
                            reply: Box::new(Response::Preview(scour_show::Look::default())),
                        });
                    } else {
                        // A drawing refused: the panel says so where nothing
                        // else is on show, and the reason is told as any is.
                        if matches!(facets, Lane::Peek) && is_flow {
                            sink(Got::Peek {
                                path: weighed,
                                reply: Box::new(Response::Flow(Default::default())),
                            });
                        }
                        let revision = match facets {
                            Lane::Search => ReplyRevision::Search(revision),
                            Lane::Grep => ReplyRevision::Grep(revision),
                            Lane::Facets | Lane::Count => ReplyRevision::Query(revision),
                            Lane::Await => ReplyRevision::Await,
                            _ if pressed => ReplyRevision::Press,
                            Lane::Places
                            | Lane::Rules
                            | Lane::Volumes
                            | Lane::Status
                            | Lane::Usage
                            | Lane::Missing
                            | Lane::Kinds
                            | Lane::Biggest
                            | Lane::Dupes
                            | Lane::Copies
                            | Lane::Tree
                            | Lane::Thumbnails
                            | Lane::Peek
                            | Lane::Archive
                            | Lane::PeekDir
                            | Lane::Warm
                            | Lane::Lens
                            | Lane::Narrow
                            | Lane::Resources
                            | Lane::Press(_)
                            | Lane::Explain => ReplyRevision::Query(revision),
                        };
                        sink(Got::Refused {
                            revision,
                            why: e.to_string(),
                        });
                    }
                }
            }
        }
    });
}

/// Collapse the interactive backlog to its last intent. The atomic guard covers
/// a newer search that has not reached this channel yet.
fn newest_queued(mut ask: Ask, rx: &Receiver<Ask>) -> Ask {
    while let Ok(next) = rx.try_recv() {
        let stop = matches!(next, Ask::Stop);
        ask = next;
        if stop {
            break;
        }
    }
    ask
}

/// A folder as a query term, and nothing at all for the whole index. Quoted: a
/// path can hold a space, and an unquoted term would end at it.
fn under(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("under:\"{path}\"")
    }
}

fn sort_of(name: &str) -> scour_core::SortKey {
    scour_core::SortKey::named(name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(generation: u64, query_revision: u64) -> Ask {
        Ask::Search {
            generation,
            query_revision,
            query: String::new(),
            sort: "modified".into(),
            descending: true,
            offset: 0,
            limit: 20,
        }
    }

    #[test]
    fn only_the_newest_queued_search_reaches_the_service() {
        let freshness = Freshness::default();
        let old = search(1, 1);
        freshness.note(&old);
        assert!(freshness.accepts(&old));

        let newest = search(3, 3);
        freshness.note(&newest);
        assert!(!freshness.accepts(&old));
        assert!(freshness.accepts(&newest));
        assert!(!freshness.accepts(&search(2, 2)));
    }

    #[test]
    fn an_interactive_backlog_is_coalesced_to_one_message() {
        let (tx, rx) = channel();
        tx.send(search(2, 2)).expect("queue second search");
        tx.send(search(3, 3)).expect("queue third search");
        let newest = newest_queued(search(1, 1), &rx);
        assert!(matches!(newest, Ask::Search { generation: 3, .. }));
        assert!(rx.try_recv().is_err(), "the backlog was drained");
    }

    #[test]
    fn sorting_does_not_expire_background_work_for_the_same_query() {
        let freshness = Freshness::default();
        let sorted = search(7, 2);
        freshness.note(&sorted);

        assert!(freshness.accepts(&Ask::Facets {
            query_revision: 2,
            query: "rapor".into(),
            half: Half::Both,
            with: Vec::new(),
        }));
        assert!(!freshness.accepts(&Ask::Count {
            query_revision: 1,
            query: "old".into(),
        }));
    }

    /// The reading is not thrown away for being newer than the search:
    /// `send_search` sends the `Explain` first, so the counter must move for it.
    #[test]
    fn a_reading_sent_before_its_search_is_still_fresh() {
        let freshness = Freshness::default();
        let reading = Ask::Explain {
            query_revision: 7,
            query: "hasan;genel".into(),
        };
        freshness.note(&reading);
        assert!(freshness.accepts(&reading));
        // And it goes stale the moment a later one is asked for.
        freshness.note(&Ask::Explain {
            query_revision: 8,
            query: "hasan;genell".into(),
        });
        assert!(!freshness.accepts(&reading));
    }

    #[test]
    fn rejected_requests_keep_their_freshness_domain() {
        assert_ne!(ReplyRevision::Search(7), ReplyRevision::Query(7));
    }
}
