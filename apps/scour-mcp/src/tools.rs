//! The tools a model is offered. Each description says what the tool is for and
//! not merely what it does, so choosing between two of them is easy.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use scour_client::Pool;
use scour_core::{FacetBy, Page, SortKey};
use scour_proto::{Request, Response};
use serde::Deserialize;

#[derive(Clone)]
pub struct Scour {
    inner: std::sync::Arc<Inner>,
    // Read by the generated `#[tool_handler]` dispatch, not by anything here.
    #[allow(dead_code)]
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Scour>,
}

struct Inner {
    /// One connection held, and not opened until something is asked. Every call
    /// takes the same path, so a service that starts later is picked up.
    client: Pool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchArgs {
    /// The query. Call `scour_syntax` for the language; a bare word matches
    /// any part of a file name.
    pub query: String,
    /// One of: modified, created, accessed, name, path, size, ext, kind.
    #[serde(default)]
    pub sort: Option<String>,
    /// Oldest, smallest or A-Z first. Newest first by default.
    #[serde(default)]
    pub ascending: Option<bool>,
    /// Rows to return. Keep it small; ask for a count instead of a long list.
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QueryArgs {
    pub query: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TreeArgs {
    /// Absolute path of the directory to list.
    pub path: String,
    /// How many levels down. One is a plain listing.
    #[serde(default)]
    pub depth: Option<u32>,
    /// Entries per level. The reply says how many were left out.
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PathArgs {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UsageArgs {
    /// The folder to weigh. Empty means everything indexed.
    #[serde(default)]
    pub path: String,
    /// How many child folders to name. Default 20.
    pub top: Option<u32>,
    /// Weigh only the files matching this query. Empty weighs all of them.
    /// With a query the answer is about those files — "where do the videos
    /// sit" — and is no longer what `du` would report for the folder.
    #[serde(default)]
    pub query: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FacetArgs {
    /// Restrict the grouping to files matching this. Empty means everything.
    #[serde(default)]
    pub query: String,
    /// `kind`, `ext`, or an absolute directory path to group by child folder.
    pub by: String,
    #[serde(default)]
    pub top: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GrepArgs {
    /// What to look for in the files: text, unless `regex` or `hex` says otherwise.
    /// As text, every word must be in the file; 'a|b' is either, '!a' not in it,
    /// '"a b"' as written, and '~word' the word or one a letter wrong, missing,
    /// extra or swapped (in a word of five letters or more; two past ten).
    pub pattern: String,
    /// Which files to read, in the query language: 'ext:rs /Projeler/',
    /// 'kind:config dm:thisweek'. Narrow it — an empty query reads everything.
    #[serde(default)]
    pub query: String,
    /// The pattern is a regular expression, matched a line at a time.
    #[serde(default)]
    pub regex: bool,
    /// The pattern is bytes in hex, 'DE AD BE EF'; '??' is any byte, and a leading
    /// '^' means at the start of the file ('^25 50 44 46' finds PDFs). Reads every
    /// file, pictures and binaries included.
    #[serde(default)]
    pub hex: bool,
    /// Upper and lower case differ. Default false.
    #[serde(default)]
    pub exact_case: bool,
    /// Also read files that are not text — programs, libraries — and find the
    /// text as UTF-16 in them. Default false.
    #[serde(default)]
    pub binary: bool,
    /// Also read databases for their words: SQLite and dBase by their rows,
    /// any other by the text in it. Default false.
    #[serde(default)]
    pub databases: bool,
    /// Search a DOCX, XLSX, ODT or UDF as the XML it is — tags, attributes,
    /// styles — rather than the text it shows. Default false.
    #[serde(default)]
    pub markup: bool,
    /// Stop at this many files with a find. Default 20.
    #[serde(default)]
    pub top: Option<u32>,
    /// Go on from here: the number a shorter answer ended with.
    #[serde(default)]
    pub from: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DupeArgs {
    /// Limit it to this folder. Empty means everything indexed.
    #[serde(default)]
    pub under: String,
    /// Ignore files smaller than this many megabytes. Default 1.
    #[serde(default)]
    pub min_mb: Option<u64>,
    /// How many megabytes may be read to confirm. 0 answers from sizes alone,
    /// instantly, and reports those groups as unconfirmed. Default 1024.
    #[serde(default)]
    pub budget_mb: Option<u64>,
    /// How many groups. Default 20.
    #[serde(default)]
    pub top: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct NoArgs {}

#[tool_router]
impl Scour {
    /// Name the service to talk to. Nothing is opened here: a server that exits at
    /// spawn is one the MCP client marks dead, and "the service is not running" is
    /// an answer a model can act on — but only as the reply to a tool call.
    pub fn new(addr: &str) -> Scour {
        Scour {
            inner: std::sync::Arc::new(Inner {
                client: Pool::new(addr, 1),
            }),
            tool_router: Self::tool_router(),
        }
    }

    /// Send a request and say the reply, with what the engine misread of it.
    fn call(&self, req: Request) -> Result<String, String> {
        // Kept because a warning arrives as offsets into this string. Here
        // rather than in each tool, so the next one gets it for free.
        let query = match &req {
            Request::Search { query, .. }
            | Request::Count { query, .. }
            | Request::Facets { query, .. } => Some(query.clone()),
            _ => None,
        };
        let r = self.ask(req)?;
        Ok(crate::render::human(&r) + &crate::render::warning(&r, query.as_deref()))
    }

    /// The reply itself, connecting or reconnecting as needed. Nothing mutating
    /// leaves here: every tool passes through, so the server is read-only because
    /// `Request::is_mutating` refuses, not because no such tool was written.
    fn ask(&self, req: Request) -> Result<Response, String> {
        if req.is_mutating() {
            return Err(crate::render::failure(&scour_core::Error::unsupported(
                format!("{}: this server is read-only", req.name()),
            )));
        }
        self.inner
            .client
            .call(req)
            .map_err(|e| crate::render::failure(&e))
    }

    #[tool(
        description = "Find files and folders by name, extension, size, date or folder. \
                       Instant, over an index of the whole filesystem — use this instead of \
                       walking directories or shelling out to find. Returns one page of \
                       results plus the total number of matches. The system's, programs' and \
                       caches' files are in it: put 'mine:' in the query for the person's own \
                       files alone. Call scour_syntax for the query language."
    )]
    fn scour_search(&self, Parameters(a): Parameters<SearchArgs>) -> Result<String, String> {
        self.call(Request::Search {
            query: whole(&a.query),
            sort: sort_of(a.sort.as_deref()),
            descending: !a.ascending.unwrap_or(false),
            page: Page {
                offset: a.offset.unwrap_or(0),
                limit: a.limit.unwrap_or(30).min(200),
                count_cap: 100_000,
            },
        })
    }

    #[tool(
        description = "Count matching files without listing them. Use this when the question \
                       is how many, or to find out whether a search is worth running at all."
    )]
    fn scour_count(&self, Parameters(a): Parameters<QueryArgs>) -> Result<String, String> {
        self.call(Request::Count {
            query: whole(&a.query),
            cap: 10_000_000,
        })
    }

    #[tool(
        description = "List a directory from the index. Bounded per level and instant even on \
                       a directory holding a million files — it reports how many entries it \
                       left out rather than returning them. Use this to explore a filesystem \
                       instead of reading directories one by one."
    )]
    fn scour_tree(&self, Parameters(a): Parameters<TreeArgs>) -> Result<String, String> {
        self.call(Request::Tree {
            path: a.path,
            depth: a.depth.unwrap_or(1).min(6),
            limit: a.limit.unwrap_or(50).min(500),
        })
    }

    #[tool(
        description = "Find files that are the same file, biggest saving first. Answers \
                       'what can I delete to get space back'. Works down from the largest \
                       files and confirms by reading and comparing them — the reply says \
                       per group whether it was confirmed or is only a size match, and a \
                       size match is NOT a duplicate. Do not delete anything on the strength \
                       of an unconfirmed group."
    )]
    fn scour_duplicates(&self, Parameters(a): Parameters<DupeArgs>) -> Result<String, String> {
        self.call(Request::Duplicates {
            under: a.under,
            min_size: a.min_mb.unwrap_or(1).saturating_mul(1024 * 1024),
            read_budget: a.budget_mb.unwrap_or(1024).saturating_mul(1024 * 1024),
            top: a.top.unwrap_or(20).min(200),
        })
    }

    #[tool(
        description = "Search inside files: which of the files a query names contain a text, \
                       a regular expression or a run of bytes, with the line each find is on. \
                       The index picks the files in a millisecond and only those are read, \
                       newest first — prefer this over grep -r or rg across the filesystem, \
                       and narrow the query ('ext:py /project/') so little is read. Bounded: \
                       it stops at a gigabyte or ten seconds and the reply says where to go \
                       on from. Office, OpenDocument, EPUB, RTF and UYAP .udf documents are \
                       read for their text, and old Turkish files in Windows-1254 are \
                       understood. Files skipped — not text, over 64 MB, pictures and video, \
                       PDF and legacy .doc/.xls/.ppt (no text reader yet) — are counted in \
                       the reply, so no find is not proof of absence."
    )]
    fn scour_grep(&self, Parameters(a): Parameters<GrepArgs>) -> Result<String, String> {
        self.call(Request::Grep {
            query: whole(&a.query),
            pattern: a.pattern,
            mode: match (a.regex, a.hex) {
                (true, _) => scour_proto::GrepMode::Regex,
                (_, true) => scour_proto::GrepMode::Hex,
                _ => scour_proto::GrepMode::Text,
            },
            exact_case: a.exact_case,
            binary: a.binary,
            databases: a.databases,
            markup: a.markup,
            sort: scour_core::SortKey::Modified,
            descending: true,
            offset: a.from.unwrap_or(0),
            top: a.top.unwrap_or(20).min(200),
            hits: 3,
            read_budget: 1 << 30,
            // The service's bound: its settings say how large a file is read.
            max_size: 0,
            timeout_ms: 10_000,
            rate_mib: 0,
        })
    }

    #[tool(description = "Everything known about one path: size, dates, type, permissions.")]
    fn scour_stat(&self, Parameters(a): Parameters<PathArgs>) -> Result<String, String> {
        self.call(Request::Stat { path: a.path })
    }

    #[tool(
        description = "What a folder weighs and which of its children weigh the most, with \
                       how old the bytes are. Answers 'what is eating my disk' in \
                       milliseconds — over the index, so it weighs what is indexed and no \
                       more: the reply names the folders a rule leaves out (caches, build \
                       trees) and anything outside the indexed roots, and those are for du. \
                       It also says which disk the folder is on and how much of it is free, \
                       as df would, and splits the sum by disk when another one is mounted \
                       inside. 'on disk' is what the filesystem reports a file at a time: \
                       on one that compresses or shares blocks (btrfs, ZFS) the sum is more \
                       than the disk really gave up, and the reply says by how much. \
                       Counts a hard-linked file once. Pass a query to weigh only part of \
                       it — 'kind:video', 'ext:log', 'dm:>1y' — which answers where a kind \
                       of file sits rather than what the folder holds."
    )]
    fn scour_disk_usage(&self, Parameters(a): Parameters<UsageArgs>) -> Result<String, String> {
        // Asked first: a folder the index does not hold has no numbers worth saying.
        let held = self.ask(Request::Coverage {
            path: a.path.clone(),
        });
        if let Ok(Response::Coverage(c)) = &held
            && let Some(only) = crate::coverage::instead(&a.path, c)
        {
            return Ok(only);
        }
        let (top, query) = (a.top.unwrap_or(20).min(200), a.query);
        let weighed = self.ask(Request::Usage {
            path: a.path.clone(),
            top,
            query: weighing(&query),
        })?;
        let mut out = crate::render::human(&weighed);
        out += &match held {
            Ok(Response::Coverage(c)) => crate::coverage::after(&c),
            Ok(_) => String::new(),
            // Said, not dropped: without it these numbers read as the whole folder.
            Err(why) => format!(
                "\nWhat the index leaves out of this folder could not be asked, so \
                 these numbers may be short of it: {why}\n"
            ),
        };
        if let (Response::Usage(u), Ok(Response::Volumes { disks, .. })) =
            (&weighed, self.ask(Request::Volumes {}))
        {
            out += &self.disks_of(&a.path, &query, &u.root, &disks);
        }
        if let Ok(Response::Status(s)) = self.ask(Request::Status {}) {
            out += &crate::coverage::behind(&s);
        }
        Ok(out)
    }

    /// The disks a weighed folder is on, each mounted inside it weighed apart.
    fn disks_of(
        &self,
        path: &str,
        query: &str,
        whole: &scour_core::DirUsage,
        disks: &[scour_proto::Disk],
    ) -> String {
        let parts = crate::volumes::parts(path, disks);
        let mut weighed = vec![whole.clone()];
        // The first is the folder itself when a disk holds it; where disks have
        // letters nothing holds them all, and every one is weighed.
        let asked = parts
            .iter()
            .skip_while(|p| p.holds)
            .take(crate::volumes::APART);
        for part in asked {
            match self.ask(Request::Usage {
                path: part.root.clone(),
                top: 0,
                query: weighing(query),
            }) {
                Ok(Response::Usage(u)) => weighed.push(u.root),
                _ => break,
            }
        }
        if parts.first().is_some_and(|p| !p.holds) {
            weighed.remove(0);
        }
        crate::volumes::after(&parts, &weighed, !query.is_empty())
    }

    #[tool(
        description = "Where this person keeps things — their Documents, Downloads and Pictures \
                       folders under whatever names their desktop uses — and which volumes do \
                       not record read times. Ask before guessing a path from a home directory, \
                       and before reading anything into an 'accessed' date: on a volume mounted \
                       `noatime` that date is when the file was created, not when it was last \
                       looked at."
    )]
    fn scour_places(&self) -> Result<String, String> {
        self.call(Request::Places {})
    }

    #[tool(
        description = "Summarise what a set of files consists of, grouped by type, by extension, \
                       or by the child folders of a directory. Answers 'what is in here' without \
                       listing anything."
    )]
    fn scour_facets(&self, Parameters(a): Parameters<FacetArgs>) -> Result<String, String> {
        let top = a.top.unwrap_or(15).min(100);
        self.call(Request::Facets {
            query: whole(&a.query),
            by: vec![match a.by.as_str() {
                "kind" => FacetBy::Kind,
                "ext" => FacetBy::Ext { top },
                dir => FacetBy::Dir {
                    path: dir.to_owned(),
                    top,
                },
            }],
        })
    }

    #[tool(
        description = "Read a query back as a sentence, without running it. The parser is \
                       forgiving — an unrecognised field is searched for as literal text — so \
                       use this when a search returns something surprising."
    )]
    fn scour_explain(&self, Parameters(a): Parameters<QueryArgs>) -> Result<String, String> {
        self.call(Request::Explain {
            query: a.query,
            cursor: None,
        })
    }

    #[tool(description = "The query language reference. Read this before composing a query.")]
    fn scour_syntax(&self, Parameters(_): Parameters<NoArgs>) -> Result<String, String> {
        self.call(Request::Syntax {})
    }

    #[tool(
        description = "Which parts of the filesystem are indexed, which folders inside them \
                       a rule leaves out, every disk with its size and free space, and \
                       whether a scan is running. Check this when a \
                       search finds nothing you expected — the answer is often that the \
                       path is outside the indexed roots, or under a folder left out."
    )]
    fn scour_sources(&self, Parameters(_): Parameters<NoArgs>) -> Result<String, String> {
        let sources = self.call(Request::Sources {})?;
        let status = self.call(Request::Status {})?;
        let disks = match self.ask(Request::Volumes {}) {
            Ok(Response::Volumes { disks, .. }) => crate::volumes::everywhere(&disks),
            _ => String::new(),
        };
        let rules = match self.ask(Request::Coverage {
            path: String::new(),
        }) {
            Ok(Response::Coverage(c)) => crate::coverage::everywhere(&c),
            _ => String::new(),
        };
        Ok(format!("{sources}{rules}\n{disks}\n{status}"))
    }
}

#[tool_handler]
impl ServerHandler for Scour {
    /// Overriding `#[tool_handler]`'s generated `get_info` replaces it silently,
    /// so the tool capability and the server name are declared here by hand —
    /// without them this introduces itself as rmcp with no tools at all.
    fn get_info(&self) -> rmcp::model::ServerInfo {
        let mut info = rmcp::model::ServerInfo::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .build(),
        );
        info.server_info =
            rmcp::model::Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        info.instructions = Some(
            "Scour indexes the filesystem and answers questions about it instantly. \
                 Prefer these tools over walking directories or running find: a search over \
                 millions of files takes about a millisecond, and every answer is bounded, \
                 so nothing here can flood the context.\n\n\
                 Start with scour_sources to see what is indexed, scour_syntax for the query \
                 language, scour_tree to look around, and scour_search to find something. \
                 When a count would answer the question, use scour_count rather than listing \
                 files.\n\n\
                 An answer is about the index, not the disk. Where a reply says a folder is \
                 left out or outside what is indexed, nothing is known about it here: use \
                 the shell for that folder.\n\n\
                 Everything is read-only."
                .into(),
        );
        info
    }
}

/// The query over the whole system, whatever a person's windows show: an agent
/// told "0 matches" of a file that is there would believe it. At the end, so a
/// warning's place in the query is still its place.
fn whole(query: &str) -> String {
    format!("{query} all:")
}

/// The same, where no query at all is the folder itself.
fn weighing(query: &str) -> String {
    if query.is_empty() {
        String::new()
    } else {
        whole(query)
    }
}

fn sort_of(s: Option<&str>) -> SortKey {
    match s.unwrap_or("modified") {
        "name" => SortKey::Name,
        "path" => SortKey::Path,
        "size" => SortKey::Size,
        "created" => SortKey::Created,
        "accessed" => SortKey::Accessed,
        "ext" => SortKey::Ext,
        "kind" => SortKey::Kind,
        _ => SortKey::Modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOWHERE: &str = "/nonexistent/scour-should-not-be-here.sock";

    /// A server with nothing to talk to is still a server: exiting at spawn loses
    /// every tool for the session, and says so only in a log nobody opens.
    #[test]
    fn a_server_starts_with_no_service_to_talk_to() {
        let s = Scour::new(NOWHERE);
        let out = s.call(Request::Sources {}).unwrap_err();
        assert!(
            out.contains("Nothing answered") && out.contains(NOWHERE),
            "should name the path nothing answered at, said: {out}"
        );
    }

    /// One attempt per call and no memory of having failed, so a service that
    /// starts late is picked up.
    #[test]
    fn a_failed_call_does_not_poison_the_next_one() {
        let s = Scour::new(NOWHERE);
        let first = s.call(Request::Sources {});
        let second = s.call(Request::Sources {});
        assert_eq!(first, second);
    }

    /// An agent asks the whole system whatever the windows show, and a warning
    /// still points at the term it is about.
    #[test]
    fn a_query_is_asked_of_the_whole_system() {
        assert_eq!(whole("kind:zurna x"), "kind:zurna x all:");
        assert_eq!(weighing(""), "", "no query is the folder itself");
    }

    /// The order matters: refusing after connecting would turn "this server is
    /// read-only" into "the service is not running" whenever it is down.
    #[test]
    fn a_request_that_would_write_is_refused_before_anything_is_opened() {
        let s = Scour::new(NOWHERE);
        let out = s.call(Request::Shutdown {}).unwrap_err();
        assert!(out.contains("read-only"), "{out}");
        assert!(
            s.inner.client.held() == 0,
            "refusing should not have opened a connection"
        );
    }
}
