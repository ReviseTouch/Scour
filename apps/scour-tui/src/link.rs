//! The connection to the service, on a thread of its own.
//!
//! The interface never waits: requests go out on worker threads and answers
//! arrive as events on the keyboard's channel. Four lanes, because `scour-ipc`
//! is one call at a time and a 20 ms facet count must not queue before a key,
//! nor a panel's 200 ms walk before the rail.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use scour_client::{Lazy, boot, count_all, rail_facets};
use scour_core::{FacetBy, Page, SortKey};
use scour_ipc::Client;
use scour_proto::{Request, Response};

pub use scour_client::TYPING_CAP;

/// What to do about the desktop's key that opens Scour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deed {
    /// What the key is now.
    Read,
    /// Bind this combination, as it was typed: `scour-hotkey` owns the spelling.
    Bind(String),
    Clear,
}

/// What the terminal asks for. Not boxed: one per user action, crossing a
/// channel once.
#[allow(clippy::large_enum_variant)]
pub enum Ask {
    /// Look at these paths again, now — this program moved them.
    Recheck(Vec<String>),
    Reread(bool),
    Search {
        /// Which keystroke this belongs to. An answer to an older one is
        /// dropped, or the list goes backwards under somebody's hands.
        generation: u64,
        query: String,
        sort: SortKey,
        descending: bool,
        offset: u32,
        limit: u32,
        cap: u32,
    },
    /// What the rail shows: the kinds, and the time strip's bands. On a lane of
    /// its own: a facet count walks the matching set, and a keystroke must not
    /// queue behind those 20 ms.
    Facets {
        generation: u64,
        query: String,
        /// Which of the two questions this is; they count over different rows.
        age: bool,
    },
    /// Where this desktop keeps things.
    Places,
    /// What the index holds, for the report.
    Stats,
    /// The same file, several times over.
    Dupes,
    /// What a folder weighs, and which of its children weigh the most.
    Usage {
        path: String,
    },
    /// What that weight is without: the folders in it a rule keeps out.
    Missing {
        path: String,
    },
    /// What the weighed folder is made of, by kind. Counted over the report's
    /// scope rather than over the search, so the two questions never mix.
    Kinds {
        path: String,
    },
    /// What can be shown of a file, and the head of it when that is text.
    Preview {
        path: String,
    },
    /// What can be seen in a file nothing else is shown of.
    Seen {
        path: String,
    },
    /// The other files of a file's size; with `read`, each held against it.
    Copies {
        path: String,
        size: u64,
        read: bool,
    },
    /// The query read back: which run of it is what. Sent beside every search;
    /// it costs the parser, not the index.
    Explain {
        generation: u64,
        query: String,
    },
    /// Exactly how many match, once the typing has stopped.
    Count {
        generation: u64,
        query: String,
    },
    /// Wait until the index moves — a long poll, on a lane of its own.
    Await {
        since: u64,
    },
    /// What the walk skips, in three groups, and which of them are off.
    Rules,
    /// Switch a rule off or on: the whole list, replaced.
    OffRules(Vec<String>),
    /// The disks, and what each is.
    Volumes,
    /// The sources and their roots, for this opening of the place lens.
    Sources {
        opening: u64,
    },
    /// The files on one disk, for this opening of the place lens: no
    /// generation of the query's, so typing neither drops it nor is dropped.
    DiskCount {
        opening: u64,
        id: String,
        query: String,
    },
    /// An answer about a disk: `index`, `leave` or `later`.
    Disk {
        volume: String,
        what: String,
    },
    /// Remember something small — the language, the face.
    Remember(scour_settings::Change),
    /// The whole result as a spreadsheet, written where the caller says.
    Export {
        query: String,
        to: String,
    },
    /// The desktop's key. Reaches no service — but travels this lane even so:
    /// binding runs `gsettings`, and a process must not start on the draw path.
    Hotkey(Deed),
    Tree {
        path: String,
    },
    Grep {
        generation: u64,
        append: bool,
        query: String,
        pattern: String,
        mode: scour_proto::GrepMode,
        exact_case: bool,
        binary: bool,
        databases: bool,
        markup: bool,
        sort: SortKey,
        descending: bool,
        offset: u32,
    },
    /// A time, type or size panel's question, on the lens lane.
    Lens(crate::v2::LensAsk),
    /// Stop: the terminal is closing.
    Done,
}

/// What comes back.
pub enum Got {
    /// A page of a search, with the offset it was asked for: two offsets of one
    /// query are both current, so the answer carries its own.
    Search {
        generation: u64,
        offset: u32,
        limit: u32,
        reply: Box<scour_core::SearchResponse>,
    },
    Tree {
        path: String,
        dirs: Vec<String>,
    },
    /// The service has a choice made here and searches by it from now on.
    Accepted,
    Grep {
        generation: u64,
        append: bool,
        reply: Box<scour_proto::GrepResponse>,
    },
    /// The rail's counts, or the strip's.
    Facets {
        generation: u64,
        /// Which of the two was asked; both groups come back in either reply.
        age: bool,
        reply: Box<scour_core::FacetResponse>,
    },
    /// The desktop's folders, and where the volumes are. The mounts are for the
    /// `Accessed` column: on a `noatime` volume it holds a creation time, and
    /// the table draws a dash instead.
    Places(Vec<(String, String)>, Vec<scour_places::Mount>),
    /// What the index holds: rows, directories, bytes on disk, sources.
    Stats(Box<scour_core::IndexStats>),
    /// A weighed folder: what it holds, and its heaviest children.
    Usage(Box<scour_core::UsageResponse>),
    /// What the weighed folder's weight is without.
    Missing(Box<scour_core::Coverage>),
    /// The report's kinds, as `(token, count)`, largest first.
    Kinds(Vec<(String, u64)>),
    /// The head of a file, and what shape it is.
    Peek(Box<scour_preview::Look>),
    /// What was seen in the file at `path`.
    Seen {
        path: String,
        flow: Box<scour_preview::flow::Flow>,
    },
    /// The other files of the peeked file's size, as `(path, verdict)`; the
    /// verdicts are empty until they are read.
    Copies {
        path: String,
        others: Vec<(String, String)>,
        total: u64,
    },
    /// Duplicate groups, largest saving first, and what they come to.
    Dupes {
        groups: Vec<(u64, u64, String)>,
        waste: u64,
    },
    /// The skip rules: three groups of `(kind, value)`, and the ids switched
    /// off. Kept apart because only the first group can be deleted.
    Rules {
        added: Vec<(String, String)>,
        config: Vec<(String, String)>,
        builtin: Vec<(String, String)>,
        off: Vec<String>,
    },
    /// The disks, for the panel and the question.
    Disks(Vec<scour_proto::Disk>),
    /// The sources, by name and roots, for an opening of the place lens.
    Sources {
        opening: u64,
        sources: Vec<(String, Vec<String>)>,
    },
    /// The files on one disk, for an opening of the place lens.
    DiskCounted {
        opening: u64,
        id: String,
        total: u64,
    },
    /// A panel's facets, by the tag it was asked with.
    LensFaceted {
        tag: u64,
        reply: Box<scour_core::FacetResponse>,
    },
    /// A panel's count, by its tag.
    LensCounted {
        tag: u64,
        total: u64,
    },
    /// Exactly how many match.
    Counted {
        generation: u64,
        total: u64,
    },
    /// The query cut into runs: where each starts, how long, and what it is.
    Explained {
        generation: u64,
        spans: Vec<scour_core::Span>,
    },
    /// The index moved: its revision, how far a walk has got when one is
    /// running, how many disks wait for an answer, and how many writes of the
    /// index have failed in a row.
    /// Revision, a walk's count, disks asking, failed writes, a newer release.
    Awake(u64, Option<u64>, u32, u32, String),
    /// A spreadsheet is being written, and how much of it so far: the whole
    /// index is 400,000 rows and 100 MB, and a still screen reads as a crash.
    Writing(u64),
    /// A spreadsheet was written, and where.
    Wrote(String),
    /// The desktop's key: what it is now, what it runs, and whether this
    /// program can write one here at all.
    Hotkey {
        desktop: String,
        key: Option<String>,
        command: String,
        can_bind: bool,
        /// Why the last deed was refused; empty when it was not.
        trouble: String,
        /// Written, but dead until the next login — KDE.
        later: bool,
    },
    /// Something that is not about a search went wrong. Not a `Trouble`, which
    /// is dropped when its keystroke is old — wrong for a file that failed.
    Failed(String),
    /// Nothing was listening, so a service is being started; the lanes are
    /// waiting on it.
    Booting,
    /// That attempt ended. `Some` is why nothing is listening even so.
    Booted(Option<String>),
    /// The service could not be reached, or said no.
    Trouble {
        generation: u64,
        why: String,
    },
}

/// The service, at the far end of a thread.
pub struct Link {
    asks: Sender<Ask>,
    slow: Sender<Ask>,
    wait: Sender<Ask>,
    lens: Sender<Ask>,
    /// The slow lane's thread, so what was queued on it can be waited for. Only
    /// this one: it carries a preference and an export, either of which somebody
    /// may quit immediately after asking for.
    slow_thread: std::sync::Mutex<Option<thread::JoinHandle<()>>>,
}

impl Link {
    /// Start talking to the service at `addr`; answers go to the returned
    /// receiver, which the event loop selects on alongside the keyboard. A
    /// service that is not there is started, with `log` for its output.
    pub fn start(addr: String, log: std::path::PathBuf) -> (Link, Receiver<Got>) {
        let (asks, inbox) = channel::<Ask>();
        let (slow, waiting) = channel::<Ask>();
        let (wait, dozing) = channel::<Ask>();
        let (lens, looking) = channel::<Ask>();
        let (gots, answers) = channel::<Got>();
        // Said from a thread of its own: the lanes below block inside `boot`,
        // and the line has to be on screen before they do.
        if scour_launch::wanted() && !scour_ipc::is_running(&addr) {
            let (addr, log, out) = (addr.clone(), log.clone(), gots.clone());
            thread::spawn(move || {
                let _ = out.send(Got::Booting);
                let outcome = boot(&addr, &log);
                let _ = out.send(Got::Booted(outcome.reason().map(str::to_string)));
            });
        }
        let fast_addr = addr.clone();
        let fast_out = gots.clone();
        let fast_log = log.clone();
        thread::spawn(move || serve(&fast_addr, &fast_log, &inbox, &fast_out));
        // Three connections, because `scour-ipc` is one call at a time and the
        // long poll holds its own for thirty seconds.
        let slow_addr = addr.clone();
        let slow_out = gots.clone();
        let slow_log = log.clone();
        let slow_thread = thread::spawn(move || serve(&slow_addr, &slow_log, &waiting, &slow_out));
        let (lens_addr, lens_out, lens_log) = (addr.clone(), gots.clone(), log.clone());
        thread::spawn(move || serve(&lens_addr, &lens_log, &looking, &lens_out));
        thread::spawn(move || serve(&addr, &log, &dozing, &gots));
        (
            Link {
                asks,
                slow,
                wait,
                lens,
                slow_thread: std::sync::Mutex::new(Some(slow_thread)),
            },
            answers,
        )
    }

    /// What a keystroke needs.
    pub fn send(&self, ask: Ask) {
        // A closed channel means the thread is gone, which is shutdown only.
        let _ = self.asks.send(ask);
    }

    /// What a keystroke can wait for.
    pub fn later(&self, ask: Ask) {
        let _ = self.slow.send(ask);
    }

    /// A panel's question: a lane of its own, so it neither waits behind
    /// typing nor holds the rail up.
    pub fn lens(&self, ask: crate::v2::LensAsk) {
        let _ = self.lens.send(Ask::Lens(ask));
    }

    /// The long poll, which holds a connection of its own.
    pub fn doze(&self, ask: Ask) {
        let _ = self.wait.send(ask);
    }

    /// Let the slow lane finish what it was given, then go: a queued export or
    /// preference is not a sent one. Bounded at 500 ms, which is more than a
    /// socket write and less than anybody notices.
    pub fn finish(&self) {
        let _ = self.slow.send(Ask::Done);
        let _ = self.asks.send(Ask::Done);
        let _ = self.lens.send(Ask::Done);
        let handle = self.slow_thread.lock().ok().and_then(|mut h| h.take());
        let Some(handle) = handle else { return };
        let waited = std::time::Instant::now();
        while !handle.is_finished() && waited.elapsed() < std::time::Duration::from_millis(500) {
            thread::sleep(std::time::Duration::from_millis(10));
        }
        if handle.is_finished() {
            let _ = handle.join();
        }
    }
}

/// Write the whole result to a file, in the pieces the service sends it in.
/// Not through `call`: it is the one request answered in more than one frame.
fn export(link: &mut Client, query: &str, to: &str, out: &Sender<Got>) -> Result<(), String> {
    use std::io::Write;
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(to).map_err(|e| format!("{to}: {e}"))?);
    let mut trouble: Option<String> = None;
    let mut bytes = 0u64;
    let mut said = 0u64;
    link.stream(
        Request::Export {
            query: query.to_string(),
            columns: Vec::new(),
        },
        |piece| match piece {
            Response::ExportChunk { csv } => match file.write_all(csv.as_bytes()) {
                Ok(()) => {
                    bytes += csv.len() as u64;
                    // Every megabyte: often enough to look alive, cheap enough.
                    if bytes - said > 1_000_000 {
                        said = bytes;
                        let _ = out.send(Got::Writing(bytes));
                    }
                    true
                }
                Err(e) => {
                    trouble = Some(e.to_string());
                    false
                }
            },
            _ => true,
        },
    )
    .map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    match trouble {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Ask the desktop about its key, or change it. Every decision is
/// `scour-hotkey`'s; this turns the answer into an event.
fn hotkey(deed: &Deed) -> Got {
    use scour_hotkey::{Applies, Hotkey, Key, Status};
    let hk = Hotkey::detect();
    let mut trouble = String::new();
    let mut later = false;
    match deed {
        Deed::Read => {}
        Deed::Bind(text) => match Key::parse(text) {
            Ok(key) => match hk.bind(&key) {
                Ok(applies) => later = applies == Applies::AfterLogin,
                Err(e) => trouble = e.to_string(),
            },
            Err(e) => trouble = e.to_string(),
        },
        Deed::Clear => {
            if let Err(e) = hk.clear() {
                trouble = e.to_string();
            }
        }
    }
    // Read back afterwards: what the desktop says it is now is the answer, not
    // what was written at it.
    let key = match hk.status() {
        Ok(Status::Bound(k)) => Some(k.to_string()),
        Ok(_) => None,
        Err(e) => {
            if trouble.is_empty() {
                trouble = e.to_string();
            }
            None
        }
    };
    Got::Hotkey {
        // Names, not words: nothing here goes through the catalogue.
        desktop: hk.desktop().name().to_owned(),
        key,
        command: hk.command(),
        can_bind: hk.can_bind(),
        trouble,
        later,
    }
}

/// The query an ask belongs to, when it belongs to one.
fn generation_of(ask: &Ask) -> Option<u64> {
    match ask {
        Ask::Search { generation, .. }
        | Ask::Facets { generation, .. }
        | Ask::Explain { generation, .. }
        | Ask::Count { generation, .. } => Some(*generation),
        _ => None,
    }
}

/// The next ask worth answering. Typing queues a search, a count and the
/// rail's facets per letter, answered one after another on one connection: a
/// question about `ra` over a million rows kept `rapor`'s first page waiting
/// two seconds. Whatever belongs to a query already replaced is dropped.
fn next_ask(inbox: &Receiver<Ask>, queued: &mut std::collections::VecDeque<Ask>) -> Option<Ask> {
    if queued.is_empty() {
        queued.push_back(inbox.recv().ok()?);
    }
    while let Ok(more) = inbox.try_recv() {
        queued.push_back(more);
    }
    let newest = queued.iter().filter_map(generation_of).max();
    queued.retain(|a| generation_of(a).is_none_or(|g| Some(g) >= newest));
    // A panel's question that a later opening or a later one for the same
    // numbers has replaced.
    let lens: Vec<crate::v2::LensAsk> = queued
        .iter()
        .filter_map(|a| match a {
            Ask::Lens(l) => Some(l.clone()),
            _ => None,
        })
        .collect();
    queued.retain(|a| match a {
        Ask::Lens(l) => !lens.iter().any(|o| l.stale_beside(o)),
        _ => true,
    });
    queued.pop_front()
}

fn serve(addr: &str, log: &std::path::Path, inbox: &Receiver<Ask>, out: &Sender<Got>) {
    let mut conn = Lazy::new(addr, log);
    let mut queued = std::collections::VecDeque::new();
    while let Some(ask) = next_ask(inbox, &mut queued) {
        if matches!(ask, Ask::Done) {
            return;
        }
        // Before the socket, because this one needs none: a machine with no
        // service running still answers about its keyboard.
        if let Ask::Hotkey(deed) = &ask {
            let _ = out.send(hotkey(deed));
            continue;
        }
        // Reconnect on every failure rather than once at startup: the service
        // is restarted far more often than the terminal is.
        let _ = conn.open();
        let generation = match &ask {
            Ask::Search { generation, .. }
            | Ask::Facets { generation, .. }
            | Ask::Explain { generation, .. }
            | Ask::Grep { generation, .. }
            | Ask::Count { generation, .. } => *generation,
            _ => 0,
        };
        let grep_append = matches!(ask, Ask::Grep { append: true, .. });
        // A change a person made, which is otherwise shown as taken.
        let pressed = matches!(
            ask,
            Ask::Remember(_) | Ask::OffRules(_) | Ask::Disk { .. } | Ask::Reread(_)
        );
        let Some(link) = conn.client() else {
            // A msgid, not a sentence: `App::upset` puts it through the
            // catalogue. The socket it failed on is in `SCOUR_TUI_TRACE`.
            let _ = out.send(Got::Trouble {
                generation,
                why: "the service cannot be reached — is scourd running?".into(),
            });
            continue;
        };
        let for_age = matches!(ask, Ask::Facets { age: true, .. });
        // The report asks the same question over its own scope; the answer
        // goes to the report's block, not to the rail.
        let for_report = matches!(ask, Ask::Kinds { .. });
        let for_lens = match &ask {
            Ask::Lens(l) => Some(l.tag),
            _ => None,
        };
        // The answer names no file; the question did.
        let for_seen = match &ask {
            Ask::Seen { path } => Some(path.clone()),
            _ => None,
        };
        let for_copies = match &ask {
            Ask::Copies { path, .. } => Some(path.clone()),
            _ => None,
        };
        let for_place = match &ask {
            Ask::Sources { opening } => Some((*opening, String::new())),
            Ask::DiskCount { opening, id, .. } => Some((*opening, id.clone())),
            _ => None,
        };
        let request = match ask {
            Ask::Search {
                query,
                sort,
                descending,
                offset,
                limit,
                cap,
                ..
            } => Request::Search {
                query,
                sort,
                descending,
                page: Page {
                    offset,
                    limit,
                    count_cap: cap,
                },
            },
            Ask::Facets { query, .. } => rail_facets(query),
            Ask::Explain { query, .. } => Request::Explain {
                query,
                // No caret: the completions this could return are not drawn.
                cursor: None,
            },
            Ask::Count { query, .. } => count_all(query),
            Ask::Await { since } => Request::Await {
                since,
                // Two requests a minute when idle, and short enough that a
                // service restarted underneath is noticed.
                timeout_ms: 30_000,
            },
            Ask::Places => Request::Places {},
            Ask::Stats => Request::Stats {},
            Ask::Preview { path } => Request::Preview {
                path,
                at: None,
                line: None,
            },
            Ask::Seen { path } => Request::Flow {
                path,
                archive: false,
            },
            Ask::Copies { path, size, read } => Request::Copies { path, size, read },
            // The whole scope and both groups: an age group is what lifts the
            // 200,000-row sampling cap, and a report that samples is a report
            // whose percentages are not the folder's.
            Ask::Kinds { path } => Request::Facets {
                query: match path.is_empty() {
                    true => String::new(),
                    false => format!("under:\"{path}\""),
                },
                by: vec![
                    FacetBy::Kind,
                    FacetBy::Age {
                        edges: scour_ui::bar_edges(),
                    },
                ],
            },
            Ask::Usage { path } => Request::Usage {
                path,
                top: 12,
                query: String::new(),
            },
            Ask::Missing { path } => Request::Coverage { path },
            Ask::Dupes => Request::Duplicates {
                under: String::new(),
                // The service's own floor and budget: one report in every face.
                min_size: 1_048_576,
                read_budget: 64 * 1_048_576,
                top: 12,
            },
            Ask::Rules => Request::Rules {},
            Ask::Volumes => Request::Volumes {},
            Ask::Sources { .. } => Request::Sources {},
            Ask::DiskCount { query, .. } => count_all(query),
            Ask::Lens(l) => match l.asked {
                crate::v2::Asked::Facets { query, by } => Request::Facets { query, by },
                crate::v2::Asked::Count { query } => count_all(query),
            },
            Ask::Disk { volume, what } => match what.as_str() {
                "later" => Request::Postpone { volume },
                how => Request::Choose {
                    volume,
                    index: how == "index",
                },
            },
            Ask::Recheck(paths) => Request::Recheck { paths },
            Ask::Reread(from_start) => Request::Reread { from_start },
            Ask::OffRules(off) => Request::SetSettings {
                change: scour_settings::Change {
                    exclude_off: Some(off),
                    ..Default::default()
                },
            },
            Ask::Remember(change) => Request::SetSettings { change },
            Ask::Tree { path } => Request::Tree {
                path,
                depth: 1,
                limit: 80,
            },
            Ask::Grep {
                query,
                pattern,
                mode,
                exact_case,
                binary,
                databases,
                markup,
                sort,
                descending,
                offset,
                ..
            } => Request::Grep {
                query,
                pattern,
                mode,
                exact_case,
                binary,
                databases,
                markup,
                sort,
                descending,
                offset,
                top: 50,
                hits: 4,
                read_budget: 256 << 20,
                // The service's bound: its settings say how large a file is read.
                max_size: 0,
                timeout_ms: 6_000,
                rate_mib: 0,
            },
            Ask::Export { query, to } => {
                // Answered in pieces, so not through `call` — `Client::stream`.
                match export(link, &query, &to, out) {
                    Ok(()) => {
                        let _ = out.send(Got::Wrote(to));
                    }
                    Err(why) => {
                        let _ = out.send(Got::Failed(why));
                    }
                }
                continue;
            }
            // Answered above, before the connection. Unreachable rather than a
            // silent fallback: reaching it means that branch is gone.
            Ask::Hotkey(_) => unreachable!("the desktop's key is answered without a socket"),
            Ask::Done => return,
        };
        let offsets = match &request {
            Request::Search { page, .. } => (page.offset, page.limit),
            _ => (0, 0),
        };
        let asked_at = std::time::Instant::now();
        let name = request.name();
        let reply = link.call(request);
        crate::app::trace(&format!(
            "{name} gen {generation} answered in {} ms",
            asked_at.elapsed().as_millis()
        ));
        if let Some(tag) = for_lens {
            // An answer that cannot be had leaves the count blank: the panel
            // has nothing to say about it, and the counter line no business.
            match reply {
                Ok(Response::Facets(reply)) => {
                    let reply = Box::new(reply);
                    let _ = out.send(Got::LensFaceted { tag, reply });
                }
                Ok(Response::Count { total, .. }) => {
                    let _ = out.send(Got::LensCounted { tag, total });
                }
                Ok(_) => {}
                Err(_) => conn.lost(),
            }
            continue;
        }
        match reply {
            Ok(Response::Search(reply)) => {
                let _ = out.send(Got::Search {
                    generation,
                    offset: offsets.0,
                    limit: offsets.1,
                    reply: Box::new(reply),
                });
            }
            Ok(Response::Facets(reply)) if for_report => {
                let mut kinds: Vec<(String, u64)> = reply
                    .groups
                    .into_iter()
                    .filter(|g| matches!(g.by, FacetBy::Kind))
                    .flat_map(|g| g.facets)
                    .map(|f| (f.key, f.count))
                    .collect();
                kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                let _ = out.send(Got::Kinds(kinds));
            }
            Ok(Response::Facets(reply)) => {
                let _ = out.send(Got::Facets {
                    generation,
                    age: for_age,
                    reply: Box::new(reply),
                });
            }
            Ok(Response::Rules {
                builtin_paths,
                builtin_dirs,
                builtin_files,
                config_paths,
                config_dirs,
                config_files,
                config_allow,
                added_paths,
                added_dirs,
                added_files,
                added_allow,
                off,
            }) => {
                let group = |rows: Vec<(&str, Vec<String>)>| -> Vec<(String, String)> {
                    rows.into_iter()
                        .flat_map(|(kind, list)| {
                            list.into_iter().map(move |v| (kind.to_string(), v))
                        })
                        .collect()
                };
                let _ = out.send(Got::Rules {
                    added: group(vec![
                        ("path", added_paths),
                        ("dir", added_dirs),
                        ("file", added_files),
                        ("allow", added_allow),
                    ]),
                    config: group(vec![
                        ("path", config_paths),
                        ("dir", config_dirs),
                        ("file", config_files),
                        ("allow", config_allow),
                    ]),
                    builtin: group(vec![
                        ("path", builtin_paths),
                        ("dir", builtin_dirs),
                        ("file", builtin_files),
                    ]),
                    off,
                });
            }
            // Nothing here reads the settings object; asking again is the check.
            Ok(Response::Settings(_)) => {}
            // A preference kept, a disk answered for: what it did comes back
            // by its own road — the next status, or the list asked after it.
            Ok(Response::Accepted) => {
                let _ = out.send(Got::Accepted);
            }
            Ok(Response::Volumes { disks, .. }) => {
                let _ = out.send(Got::Disks(disks));
            }
            Ok(Response::Explain { spans, .. }) => {
                let _ = out.send(Got::Explained { generation, spans });
            }
            Ok(Response::Count { total, .. }) => match for_place {
                Some((opening, id)) => {
                    let _ = out.send(Got::DiskCounted { opening, id, total });
                }
                None => {
                    let _ = out.send(Got::Counted { generation, total });
                }
            },
            Ok(Response::Sources { sources }) => {
                let _ = out.send(Got::Sources {
                    opening: for_place.map_or(0, |p| p.0),
                    sources: sources.into_iter().map(|s| (s.name, s.roots)).collect(),
                });
            }
            Ok(Response::Status(st)) => {
                let _ = out.send(Got::Awake(
                    st.revision,
                    st.scanning.then_some(st.scanned),
                    st.asking,
                    st.unwritten,
                    st.newer,
                ));
            }
            Ok(Response::Preview(look)) => {
                let _ = out.send(Got::Peek(Box::new(look)));
            }
            Ok(Response::Flow(flow)) => {
                let _ = out.send(Got::Seen {
                    path: for_seen.unwrap_or_default(),
                    flow: Box::new(flow),
                });
            }
            Ok(Response::Copies { others, total, .. }) => {
                let _ = out.send(Got::Copies {
                    path: for_copies.unwrap_or_default(),
                    others: others.into_iter().map(|o| (o.path, o.verdict)).collect(),
                    total,
                });
            }
            Ok(Response::Usage(usage)) => {
                let _ = out.send(Got::Usage(Box::new(usage)));
            }
            Ok(Response::Coverage(missing)) => {
                let _ = out.send(Got::Missing(Box::new(missing)));
            }
            Ok(Response::Stats(stats)) => {
                let _ = out.send(Got::Stats(Box::new(stats)));
            }
            Ok(Response::Duplicates { groups, waste, .. }) => {
                let _ = out.send(Got::Dupes {
                    groups: groups
                        .into_iter()
                        .map(|g| {
                            let count = g.paths.len() as u64;
                            (g.size, count, g.paths.first().cloned().unwrap_or_default())
                        })
                        .collect(),
                    waste,
                });
            }
            Ok(Response::Places(places)) => {
                let mounts = places.mounts.clone();
                let _ = out.send(Got::Places(
                    places
                        .places
                        .into_iter()
                        .map(|p| (p.label, p.path))
                        .collect(),
                    mounts,
                ));
            }
            Ok(Response::Tree { root, .. }) => {
                let dirs = root
                    .nodes
                    .into_iter()
                    .filter(|n| n.is_dir)
                    .map(|n| n.path)
                    .collect();
                let _ = out.send(Got::Tree {
                    path: root.path,
                    dirs,
                });
            }
            Ok(Response::Grep(r)) => {
                let _ = out.send(Got::Grep {
                    generation,
                    append: grep_append,
                    reply: Box::new(r),
                });
            }
            Ok(other) => {
                let _ = out.send(Got::Trouble {
                    generation,
                    why: format!("unexpected reply: {other:?}"),
                });
            }
            Err(e) => {
                // A refused query and a dead socket arrive the same way, so the
                // connection goes either way: reconnecting is ~100 µs.
                conn.lost();
                let why = e.to_string();
                let _ = out.send(if pressed {
                    Got::Failed(why)
                } else {
                    Got::Trouble { generation, why }
                });
            }
        }
    }
}
