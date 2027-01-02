//! The command line: a client and only a client. It holds no index, walks no
//! filesystem and does not link the engine — it opens a socket and speaks
//! [`scour_proto`]. `--json` prints the protocol type serialised directly, so
//! there is no second format to keep in step.

mod render;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use scour_core::{FacetBy, Maintenance, Page, SortKey};
use scour_ipc::Client;
use scour_proto::Request;

#[derive(Debug, Parser)]
#[command(name = "scour", about = "Instant file search", version)]
struct Args {
    /// Talk to a service listening here.
    #[arg(long, global = true, value_name = "PATH")]
    socket: Option<String>,
    /// Print the raw protocol reply.
    #[arg(long, global = true)]
    json: bool,
    /// How many results. Must come *before* the query.
    #[arg(long, short = 'n', default_value_t = fits())]
    limit: u32,
    /// What to order by. Must come *before* the query.
    #[arg(long, short, default_value = "relevance")]
    sort: Sort,
    #[command(subcommand)]
    command: Option<Command>,
    /// A query, when no subcommand is given. Everything from here on is the
    /// query, flags included: put options first, or use `scour search`.
    #[arg(trailing_var_arg = true)]
    query: Vec<String>,
}

/// The clients `mcp-config` knows how to speak to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum McpClient {
    ClaudeDesktop,
    ClaudeCode,
    Codex,
    Cursor,
    Gemini,
    Vscode,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Search for files.
    Search {
        query: Vec<String>,
        #[arg(long, short, default_value = "modified")]
        sort: Sort,
        /// Oldest, smallest or A-Z first.
        #[arg(long, short)]
        ascending: bool,
        #[arg(long, short = 'n', default_value_t = fits())]
        limit: u32,
        #[arg(long, short, default_value_t = 0)]
        offset: u32,
        /// Stop counting matches here. Capped totals are printed with a `+`.
        #[arg(long, default_value_t = 100_000)]
        count_cap: u32,
    },
    /// Write everything that matches to a spreadsheet.
    ///
    /// The whole matching set, in the index's own order rather than sorted.
    Export {
        query: Vec<String>,
        /// Where to write it. Left out, it goes to standard output.
        #[arg(long, short)]
        out: Option<std::path::PathBuf>,
        /// The columns, comma-separated, in order: `name path full ext size disk
        /// mtime ctime atime kind perm user group items`.
        #[arg(long, short)]
        columns: Option<String>,
    },
    /// How many files match.
    Count { query: Vec<String> },
    /// Group the matching files.
    Facets {
        query: Vec<String>,
        /// kind, ext, or a directory path.
        #[arg(long, short, default_value = "kind")]
        by: String,
        #[arg(long, short = 'n', default_value_t = 10)]
        top: u32,
    },
    /// List a directory, from the index.
    Tree {
        path: String,
        #[arg(long, short, default_value_t = 1)]
        depth: u32,
        #[arg(long, short = 'n', default_value_t = 50)]
        limit: u32,
    },
    /// Everything known about one path.
    Stat { path: String },
    /// What the walk skips, built in and configured.
    Rules,
    /// This desktop's own folders, and which volumes record read times.
    Places,
    /// The disks this machine has, and whether each is indexed.
    Volumes {
        /// Index this disk, by the id at the end of its line.
        #[arg(long, value_name = "ID", conflicts_with = "leave")]
        index: Option<String>,
        /// Leave this disk out for good.
        #[arg(long, value_name = "ID")]
        leave: Option<String>,
    },
    /// What can be shown of a file, and the head of it when that is text.
    Preview { path: String },
    /// What a folder weighs, and which of its children weigh the most.
    Du {
        /// Empty for everything indexed.
        #[arg(default_value = "")]
        path: String,
        #[arg(long, short = 'n', default_value_t = 20)]
        top: u32,
        /// Weigh only the files matching this query. The answer is then about
        /// those files rather than about the disk.
        #[arg(long, short = 'q', default_value = "")]
        query: String,
    },
    /// Which files hold this text: the query says which files to read.
    ///
    /// `scour grep TODO ext:rs /Projeler/` reads the newest first and stops at
    /// `-n` files, a gigabyte or ten seconds; `--from` goes on where it stopped.
    Grep {
        /// What to look for: every word, `a|b` either, `!a` not in the file,
        /// `"a b"` as written, `~word` the word or one a letter off.
        pattern: String,
        /// Which files, in the query language. Left out: every file indexed.
        query: Vec<String>,
        /// The pattern is a regular expression, read a line at a time.
        #[arg(long, short = 'e', conflicts_with = "hex")]
        regex: bool,
        /// The pattern is bytes, in hex: `"DE AD BE EF"`; `??` is any byte, and a
        /// leading `^` means at the start of the file. Reads every file, pictures and
        /// binaries included.
        #[arg(long)]
        hex: bool,
        /// `a` is not `A`.
        #[arg(long, short = 'c')]
        case: bool,
        /// Read what is not text too — programs, libraries, images' headers —
        /// and look for the text as UTF-16 in it.
        #[arg(long, short = 'b')]
        binary: bool,
        /// Read databases for their words: SQLite and dBase by their rows,
        /// Access, MySQL and the rest by the text in them.
        #[arg(long, short = 'd')]
        databases: bool,
        /// Search a DOCX, XLSX, ODT or UDF as the XML it is — tags,
        /// attributes, styles — rather than the text it shows.
        #[arg(long)]
        markup: bool,
        /// Stop at this many files with a find.
        #[arg(long, short = 'n', default_value_t = 50)]
        top: u32,
        /// Lines shown from one file. Zero lists the files alone.
        #[arg(long, default_value_t = 3)]
        lines: u32,
        /// How much may be read, in megabytes. Zero: as much as the time allows.
        #[arg(long, default_value_t = 1024)]
        budget_mb: u64,
        /// Files larger than this many megabytes are not opened; left out, as
        /// large as the settings say (64 unless changed). Zero: none is.
        #[arg(long)]
        max_mb: Option<u64>,
        /// Give up after this many seconds, and say where.
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Go on from here: the number a shorter answer ended with.
        #[arg(long, default_value_t = 0)]
        from: u32,
        /// Read no faster than this many megabytes a second, leaving the disk
        /// to others. Zero: as fast as it goes.
        #[arg(long, default_value_t = 0)]
        rate_mb: u32,
    },
    /// The same file, several times over — largest saving first.
    ///
    /// Works down from the biggest; `--budget-mb 0` reads nothing and answers from sizes alone.
    Dupes {
        /// Empty for everything indexed.
        #[arg(default_value = "")]
        under: String,
        /// Ignore anything smaller, in megabytes.
        #[arg(long, default_value_t = 1)]
        min_mb: u64,
        /// How much may be read confirming, in megabytes. Zero reads nothing.
        #[arg(long, default_value_t = 1024)]
        budget_mb: u64,
        #[arg(long, short = 'n', default_value_t = 20)]
        top: u32,
    },
    /// Read a query back without running it.
    Explain { query: Vec<String> },
    /// The query language reference.
    Syntax,
    /// Open another face — the window, the terminal or the browser.
    ///
    /// Remembered as the one to open next time.
    Faces {
        /// `window`, `tui` or `browser`. Left out, it says which is current.
        face: Option<String>,
    },
    /// What Scour does, and which of its four faces does it.
    Features,
    /// What Scour does with a file, by its extension: how it is previewed,
    /// whether its pages are made or it flows, and where its words are read.
    Formats,
    /// The configured sources.
    Sources,
    /// What the service is doing.
    Status,
    /// What the index contains.
    Stats,
    /// Stop the service, to start it again with an edited config.toml.
    ///
    /// The next face that opens starts it. Under systemd, restart the unit
    /// instead: a service a face starts has no fanotify mark.
    Stop,
    /// Walk the filesystem again.
    Rescan {
        /// Narrow it to one subtree.
        path: Option<String>,
    },
    /// Empty the index and walk every disk again, from nothing.
    ///
    /// Searches find little until the walk is done; `scour status` says when.
    Reset {
        /// Do it. Without this, it only says what it would do.
        #[arg(long)]
        yes: bool,
    },
    /// What the service holds on this machine: its files and where they are,
    /// its memory and processor time, and Scour's other programs running.
    Resources {
        /// Empty the previews or the page window's browser profile. The index
        /// has `reset`, the documents' text `texts --clear`.
        #[arg(long, value_enum)]
        clear: Option<Clearable>,
        /// Stop the service and have it start again, once its index is written.
        #[arg(long)]
        restart: bool,
    },
    /// Housekeeping: flush, compact or rebuild.
    Maintain {
        #[arg(default_value = "flush")]
        level: Level,
    },
    /// The desktop key that opens Scour: what it is, and setting it.
    ///
    /// With nothing after it, what this desktop says the key is now.
    Hotkey {
        #[command(subcommand)]
        action: Option<HotkeyAction>,
    },
    /// How a search reads its words: accents, and typing mistakes.
    ///
    /// With nothing after it, how they are read now. Every face reads them
    /// the same way: the service keeps the answer.
    Words {
        /// `ignore`: `cafe` also finds `café`. `exact`: a letter is only itself.
        #[arg(long, value_enum)]
        accents: Option<Accents>,
        /// `offer` near matches when a search finds nothing, forgive `always`, or `off`.
        #[arg(long, value_enum)]
        typos: Option<Typos>,
    },
    /// Whose files a search shows: `mine` leaves out what the system,
    /// programs, caches and builds keep; `all` is everything indexed.
    ///
    /// With nothing after it, which it is now. Every face shows the same: the
    /// service keeps the answer. One query says otherwise with `all:` or `mine:`.
    Reach {
        #[arg(value_enum)]
        set: Option<Reach>,
    },
    /// Documents' kept text — PDF, legacy Office, e-mail: what is kept,
    /// where, and how much. A flag changes it for every face.
    Texts {
        /// Forget every kept text; the next search reads the documents again.
        #[arg(long)]
        clear: bool,
        /// `on` keeps documents' text after a search reads them, `off` does not.
        #[arg(long, value_enum)]
        keep: Option<OnOff>,
        /// Megabytes of compressed text kept at most; zero is the default.
        #[arg(long)]
        max_mb: Option<u32>,
        /// Where it is kept; an empty string is beside the settings.
        #[arg(long)]
        dir: Option<String>,
        /// `on` reads documents ahead of any search while nobody uses the machine.
        #[arg(long, value_enum)]
        ahead: Option<OnOff>,
    },
    /// Whether a newer release is out. `on` asks GitHub once a day and says
    /// so in `status` and in every window; `off` never asks. Nothing is
    /// downloaded. With nothing after it, whether it is on.
    Updates {
        #[arg(value_enum)]
        set: Option<OnOff>,
    },
    /// Print the MCP configuration to paste into a client.
    McpConfig {
        /// Which client: `claude-desktop`, `claude-code`, `codex`, `cursor`, `gemini`, `vscode`.
        #[arg(long = "for", value_enum, default_value_t = McpClient::ClaudeDesktop)]
        client: McpClient,
    },
    /// Where the settings and the index live.
    Where,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Clearable {
    Previews,
    Page,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Reach {
    Mine,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Accents {
    Ignore,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Typos {
    Off,
    Offer,
    Always,
}

impl Typos {
    /// The word `scour_settings::Settings::typos` keeps: empty is the offer.
    fn kept(self) -> &'static str {
        match self {
            Typos::Off => "off",
            Typos::Offer => "",
            Typos::Always => "always",
        }
    }
}

/// What to do about that key.
#[derive(Debug, Subcommand)]
enum HotkeyAction {
    /// Bind this combination: `super+f`, `ctrl+alt+s`, `super+space`. Windows
    /// takes two of Ctrl, Alt and Shift (`ctrl+alt+f`), never the Windows
    /// key; on a Mac `super` is Command (`cmd+shift+f`).
    Set { key: String },
    /// Take the binding off again.
    Clear,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Sort {
    /// How well the name answers the query — the only order that depends on
    /// what was typed.
    Relevance,
    Name,
    Path,
    Size,
    Modified,
    Created,
    Accessed,
    Ext,
    Kind,
}

impl From<Sort> for SortKey {
    fn from(s: Sort) -> SortKey {
        match s {
            Sort::Relevance => SortKey::Relevance,
            Sort::Name => SortKey::Name,
            Sort::Path => SortKey::Path,
            Sort::Size => SortKey::Size,
            Sort::Modified => SortKey::Modified,
            Sort::Created => SortKey::Created,
            Sort::Accessed => SortKey::Accessed,
            Sort::Ext => SortKey::Ext,
            Sort::Kind => SortKey::Kind,
        }
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Level {
    Flush,
    Compact,
    Rebuild,
}

impl From<Level> for Maintenance {
    fn from(l: Level) -> Maintenance {
        match l {
            Level::Flush => Maintenance::Flush,
            Level::Compact => Maintenance::Compact,
            Level::Rebuild => Maintenance::Rebuild,
        }
    }
}

/// How many rows a listing prints when nobody said: five at a terminal, so the
/// summary line stays on screen, and a fixed forty when piped, because output
/// that varies with an attached terminal cannot be scripted against.
fn fits() -> u32 {
    use std::io::IsTerminal;
    fits_for(std::io::stdout().is_terminal())
}

fn fits_for(is_terminal: bool) -> u32 {
    const PIPED: u32 = 40;
    const SHOWN: u32 = 5;
    if is_terminal { SHOWN } else { PIPED }
}

fn main() -> Result<()> {
    // Rust ignores SIGPIPE at start-up, so `scour status | head` would panic in
    // println!; the default disposition ends the process quietly, as every other
    // tool does. The export keeps its own check, for the count it prints after.
    #[cfg(unix)]
    // SAFETY: a signal disposition, set before any thread exists.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args = Args::parse();

    // These five need no service — which is what you reach for when the service
    // is the thing that is not working.
    match &args.command {
        // The only one with an exit code of its own: 1 a tool refused, 2 not a
        // key. Everything else here is `anyhow`'s 0 or 1.
        Some(Command::Hotkey { action }) => {
            let deed = match action {
                None => render::Deed::Show,
                Some(HotkeyAction::Set { key }) => render::Deed::Set(key),
                Some(HotkeyAction::Clear) => render::Deed::Clear,
            };
            std::process::exit(render::hotkey(deed, args.json));
        }
        Some(Command::McpConfig { client }) => return render::mcp_config(*client),
        Some(Command::Where) => return render::locations(),
        Some(Command::Features) => {
            print!("{}", scour_ui::faces::table());
            return Ok(());
        }
        Some(Command::Formats) => {
            print!("{}", scour_formats::table());
            return Ok(());
        }
        Some(Command::Faces { face }) => {
            return render::faces(face.as_deref(), args.socket.as_deref());
        }
        Some(Command::Reset { yes: false }) => {
            eprintln!("{}", render::reset_warning());
            std::process::exit(2);
        }
        _ => {}
    }

    let addr = args
        .socket
        .clone()
        .unwrap_or_else(|| scour_config::Config::load_or_default().0.socket());
    let mut client = Client::connect(&addr).with_context(|| {
        format!("no Scour service is listening on {addr}. Start one with `scourd`.")
    })?;

    // Before `build`: an export is a run of frames written as they arrive, not
    // one request and one reply.
    if let Some(Command::Export {
        query,
        out,
        columns,
    }) = &args.command
    {
        return run_export(
            &mut client,
            &query.join(" "),
            out.as_deref(),
            columns.as_deref(),
        );
    }

    let request = build(&args)?;
    // The query text must survive the call: warnings arrive as offsets into it,
    // and `explain` prints it back coloured.
    let echo = match &request {
        scour_proto::Request::Explain { query, .. }
        | scour_proto::Request::Search { query, .. }
        | scour_proto::Request::Count { query, .. }
        | scour_proto::Request::Facets { query, .. } => Some(query.clone()),
        _ => None,
    };
    let reply = client.call(request)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&reply)?);
        return Ok(());
    }
    // The flags' own words, so what is printed can be typed back.
    if let (Some(Command::Words { .. }), scour_proto::Response::Settings(kept)) =
        (&args.command, &reply)
    {
        println!(
            "accents  {}",
            if kept.accents_exact {
                "exact"
            } else {
                "ignore"
            }
        );
        println!(
            "typos    {}",
            match kept.typos.as_str() {
                "off" => "off",
                "always" => "always",
                _ => "offer",
            }
        );
        return Ok(());
    }
    if let (Some(Command::Reach { .. }), scour_proto::Response::Settings(kept)) =
        (&args.command, &reply)
    {
        println!("{}", if kept.own_only() { "mine" } else { "all" });
        return Ok(());
    }
    if let (Some(Command::Reach { set: Some(set) }), scour_proto::Response::Accepted) =
        (&args.command, &reply)
    {
        println!("{}", if *set == Reach::Mine { "mine" } else { "all" });
        return Ok(());
    }
    if let (Some(Command::Updates { .. }), scour_proto::Response::Settings(kept)) =
        (&args.command, &reply)
    {
        println!("{}", if kept.updates_off { "off" } else { "on" });
        return Ok(());
    }
    render::human(&reply, echo.as_deref())?;
    // After the weights, what they are without. A service too old to be asked
    // says nothing, as it always did.
    if let Some(Command::Du { path, .. }) = &args.command
        && let Ok(scour_proto::Response::Coverage(c)) =
            client.call(scour_proto::Request::Coverage { path: path.clone() })
    {
        render::left_out(path, &c);
    }
    Ok(())
}

/// Write an export where it was asked for, a frame at a time. The escaping is
/// the service's, done once in `scour_export`, so every face writes one format.
/// The flush is checked: an export that fills the disk must not exit zero.
fn run_export(
    client: &mut Client,
    query: &str,
    out: Option<&std::path::Path>,
    columns: Option<&str>,
) -> Result<()> {
    use std::io::Write;

    let columns: Vec<String> = columns
        .map(|c| {
            c.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut sink: Box<dyn Write> = match out {
        Some(p) => Box::new(std::io::BufWriter::new(
            std::fs::File::create(p).with_context(|| format!("cannot write {}", p.display()))?,
        )),
        None => Box::new(std::io::BufWriter::new(std::io::stdout().lock())),
    };

    // The reason has to survive the `false` that stops the stream: the service
    // is told only "stop", so a full disk would otherwise look like success.
    let mut failed: Option<std::io::Error> = None;
    let done = client.stream(
        Request::Export {
            query: query.to_owned(),
            columns,
        },
        |piece| match piece {
            scour_proto::Response::ExportChunk { csv } => match sink.write_all(csv.as_bytes()) {
                Ok(()) => true,
                Err(e) => {
                    failed = Some(e);
                    false
                }
            },
            // A frame this binary does not know is ignored, not refused: a
            // newer service must not stop an export that is writing its rows.
            _ => true,
        },
    );
    // A closed pipe is not an error: Rust ignores `SIGPIPE` at start-up, so
    // `scour export | head` would otherwise fail where every other tool is quiet.
    if let Some(e) = failed {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(e).context("the export could not be written");
    }
    let done = done?;
    if let Err(e) = sink.flush() {
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            return Err(e).context("the export could not be written");
        }
        return Ok(());
    }
    drop(sink);
    // The row count on stderr, so it lands in neither the file nor the pipe. It
    // matches `scour count` for the same query, which is how a reader checks.
    if let scour_proto::Response::ExportDone { rows } = done {
        eprintln!("{rows}");
    }
    Ok(())
}

fn build(args: &Args) -> Result<Request> {
    let join = |v: &[String]| v.join(" ");
    Ok(match &args.command {
        // No subcommand: everything after the program name is the query.
        None => Request::Search {
            query: join(&args.query),
            sort: args.sort.into(),
            descending: true,
            page: Page::new(0, args.limit),
        },
        Some(Command::Search {
            query,
            sort,
            ascending,
            limit,
            offset,
            count_cap,
        }) => Request::Search {
            query: join(query),
            sort: (*sort).into(),
            descending: !*ascending,
            page: Page {
                offset: *offset,
                limit: *limit,
                count_cap: *count_cap,
            },
        },
        Some(Command::Count { query }) => Request::Count {
            query: join(query),
            cap: 1_000_000,
        },
        Some(Command::Facets { query, by, top }) => Request::Facets {
            query: join(query),
            by: vec![match by.as_str() {
                "kind" => FacetBy::Kind,
                "ext" => FacetBy::Ext { top: *top },
                dir => FacetBy::Dir {
                    path: dir.to_owned(),
                    top: *top,
                },
            }],
        },
        Some(Command::Tree { path, depth, limit }) => Request::Tree {
            path: path.clone(),
            depth: *depth,
            limit: *limit,
        },
        Some(Command::Stat { path }) => Request::Stat { path: path.clone() },
        // `main` sends this itself. Unreachable rather than a silent fallback:
        // reaching it means the early return is gone and the request is wrong.
        Some(Command::Export { .. }) => unreachable!("an export is streamed in main"),
        Some(Command::Grep {
            pattern,
            query,
            regex,
            hex,
            case,
            binary,
            databases,
            markup,
            top,
            lines,
            budget_mb,
            max_mb,
            seconds,
            from,
            rate_mb,
        }) => Request::Grep {
            query: join(query),
            pattern: pattern.clone(),
            mode: match (*regex, *hex) {
                (true, _) => scour_proto::GrepMode::Regex,
                (_, true) => scour_proto::GrepMode::Hex,
                _ => scour_proto::GrepMode::Text,
            },
            exact_case: *case,
            binary: *binary,
            databases: *databases,
            markup: *markup,
            sort: SortKey::Modified,
            descending: true,
            offset: *from,
            top: *top,
            hits: *lines,
            read_budget: budget_mb.saturating_mul(1024 * 1024),
            max_size: match max_mb {
                None => 0,
                Some(0) => u64::MAX,
                Some(mb) => mb.saturating_mul(1024 * 1024),
            },
            timeout_ms: seconds.saturating_mul(1000),
            rate_mib: *rate_mb,
        },
        Some(Command::Dupes {
            under,
            min_mb,
            budget_mb,
            top,
        }) => Request::Duplicates {
            under: under.clone(),
            min_size: min_mb.saturating_mul(1024 * 1024),
            read_budget: budget_mb.saturating_mul(1024 * 1024),
            top: *top,
        },
        Some(Command::Du { path, top, query }) => Request::Usage {
            path: path.clone(),
            top: *top,
            query: query.clone(),
        },
        Some(Command::Explain { query }) => Request::Explain {
            query: join(query),
            // A command line has no caret, so there is nothing to complete.
            cursor: None,
        },
        Some(Command::Rules) => Request::Rules {},
        Some(Command::Places) => Request::Places {},
        Some(Command::Volumes { index, leave }) => match (index, leave) {
            (Some(volume), _) => Request::Choose {
                volume: volume.clone(),
                index: true,
            },
            (_, Some(volume)) => Request::Choose {
                volume: volume.clone(),
                index: false,
            },
            _ => Request::Volumes {},
        },
        Some(Command::Words {
            accents: None,
            typos: None,
        }) => Request::Settings {},
        Some(Command::Words { accents, typos }) => Request::SetSettings {
            change: scour_settings::Change {
                accents_exact: accents.map(|a| a == Accents::Exact),
                typos: typos.map(|t| t.kept().to_owned()),
                ..Default::default()
            },
        },
        Some(Command::Reach { set: None }) => Request::Settings {},
        Some(Command::Reach { set: Some(set) }) => Request::SetSettings {
            change: scour_settings::Change {
                reach: Some(if *set == Reach::Mine { "mine" } else { "" }.to_owned()),
                ..Default::default()
            },
        },
        Some(Command::Updates { set: None }) => Request::Settings {},
        Some(Command::Updates { set: Some(set) }) => Request::SetSettings {
            change: scour_settings::Change {
                updates_off: Some(*set == OnOff::Off),
                ..Default::default()
            },
        },
        Some(Command::Texts { clear: true, .. }) => Request::ForgetTexts {},
        Some(Command::Texts {
            keep: None,
            max_mb: None,
            dir: None,
            ahead: None,
            ..
        }) => Request::Texts {},
        Some(Command::Texts {
            keep,
            max_mb,
            dir,
            ahead,
            ..
        }) => Request::SetSettings {
            change: scour_settings::Change {
                texts_off: keep.map(|k| k == OnOff::Off),
                texts_max_mb: *max_mb,
                texts_dir: dir.clone(),
                texts_ahead: ahead.map(|a| a == OnOff::On),
                ..Default::default()
            },
        },
        Some(Command::Preview { path }) => Request::Preview {
            path: path.clone(),
            at: None,
            line: None,
        },
        Some(Command::Syntax) => Request::Syntax {},
        Some(Command::Sources) => Request::Sources {},
        Some(Command::Status) => Request::Status {},
        Some(Command::Stats) => Request::Stats {},
        Some(Command::Stop) => Request::Shutdown {},
        Some(Command::Rescan { path }) => Request::Rescan { path: path.clone() },
        Some(Command::Reset { .. }) => Request::Reset {},
        Some(Command::Resources { restart: true, .. }) => Request::Restart {},
        Some(Command::Resources {
            clear: Some(what), ..
        }) => Request::Clear {
            what: match what {
                Clearable::Previews => scour_proto::HeldKind::Previews,
                Clearable::Page => scour_proto::HeldKind::Page,
            },
        },
        Some(Command::Resources { .. }) => Request::Resources {},
        Some(Command::Maintain { level }) => Request::Maintain {
            level: (*level).into(),
        },
        Some(
            Command::McpConfig { .. }
            | Command::Where
            | Command::Features
            | Command::Formats
            | Command::Faces { .. }
            | Command::Hotkey { .. },
        ) => {
            unreachable!("handled before connecting")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_count_leaves_room_for_the_summary_and_the_prompt() {
        use std::io::IsTerminal;
        assert_eq!(fits_for(true), 5, "a terminal gets five rows");
        assert_eq!(fits_for(false), 40, "piped output gets forty rows");
        assert_eq!(fits(), fits_for(std::io::stdout().is_terminal()));
    }
}
