# Scour — working agreement

The contract. A change to the CLI surface, the MCP surface, the wire protocol
or a `scour-core` trait changes this file in the same commit. When this file
and the code disagree, the code is a bug.

## The one architectural rule

**Nothing but `scour-core` may be depended on by more than one layer.** Core
is `types/` and `traits/`, with no I/O and no dependency beyond `serde` and
`bitflags`. Everything else is an implementation in its own crate:

| layer | crates | knows about |
|---|---|---|
| contract | `scour-core` | nothing |
| language | `scour-query` | the syntax, no backend |
| wire | `scour-proto`, `scour-ipc`, `scour-client` | the message shape, the socket, a connection held and opened again |
| implementations | `scour-index-native`, `scour-source-fs`, `scour-config`, `scour-i18n`, … | one technology each |
| orchestration | `scour-engine` | `Box<dyn Source>`, `Arc<dyn Index>` — no concrete types |
| wiring | `apps/scourd` | **the only place concrete types are named** (`src/wire.rs`) |
| faces | `scour`, `scour-mcp`, `scour-web`, `scour-gui`, `scour-tui` | `scour-proto` and `scour-client` only |

`apps/scourd/tests/layers.rs` checks this table: a face linking the engine,
a leaf crate linking Scour, a face that shows files by anything but
`scour-show`, or anything but the service naming an index fails `cargo test`.

If an implementation crate needs another implementation crate, the trait it
needs is missing from core. Add the trait, not the dependency. `scour-engine`
never contains the word `notify`, `ignore`, or the name of an index.

## Language

Identifiers, comments, tests, commits: **English**. User-facing text is an
English msgid translated through `scour-i18n`; the core returns typed errors,
never sentences. Turkish *behaviour* stays: case folding (`İ`/`ı`), the Turkish
query aliases, locale-aware ordering.

## Layout

`lib.rs` is `mod` and `pub use` only. A file is named after the one concept in
it — no `utils.rs`. About 300 lines a file, 40 a function; exceed on purpose,
not by accident. Tests in `tests/smoke.rs` against the public API; inline
`#[cfg(test)]` for internals. New feature, new test.

## Measurement

A performance claim carries the command that produced it, in
`docs/MEASUREMENTS.md`, with a before and an after from two binaries run
alternately. `scour-index-native` checks every query shape against
`scour-mock::brute_force`; three fast wrong answers were caught only there.

## Comments

For the reader who did not write the code, and short. A doc comment says
**what**, in one or two lines. An inline comment states an **invariant or a
number** the code cannot show, in one line. **No history** — git is the
archive. No Turkish. `scripts/comments` reports density; about one comment line
per ten of code, and no block longer than three lines.

## Surfaces

### Wire — `scour-proto`

Newline-delimited JSON over a local socket; a reply carries the `id` of its
call. Queries cross as **text**: the service parses, so the language means one
thing. `Response` is internally tagged, so a variant holds a struct or named
fields, never a bare string; `every_response_round_trips` guards it.

| op | writes | |
|---|---|---|
| `search` | | `query`, `sort`, `descending`, `page{offset,limit,count_cap}` → rows, `rows_visited`, `rows_built`; a query with `content:` is answered from the files as they are read — `total` is a floor and `capped` true until every candidate is, and `revision` moves as rows arrive; once the index moves under a reading it is done again as far as it had got, opening only the files whose path, size or modification time changed (verdicts are trusted for five minutes), and the revision moves when it takes the old one's place; normal searches never unpack `.zip` archives, while `zip:` (alias `inzip:`, `.zip` entries only; `withzip:` for disk + `.zip` together) walks real `.zip` archives (skipping packages and Office/EPUB containers, `Kind::Package` vs `Kind::Archive`, grouped under `kind:extractable`), caches their central directories in `zip-dirs.zst`, answers virtual `archive.zip!/member` rows, and with `content:` streams compressed members and nested documents through `scour-textcache`; a first page that found nothing may carry `similar{total,capped,query}` — what its words nearly name, and the `fuzzy:` query that shows them; one of somebody's own files alone may carry `elsewhere{total,capped}` — what the same query finds in the rest of the system, counted to 1,000 |
| `count` | | `query`, `cap` — a floor when `capped` |
| `facets` | | `query`, `by`: a list of `kind`/`ext{top}`/`dir{path,top}`/`age{edges}`/`size{edges}`, one walk for all of them; `size` bands are bytes, a row in the first edge it is not above, as `size:` reads it, past the last `larger`; any `age` or `size` group lifts the 200,000-row sampling cap |
| `tree` | | `path`, `depth`, `limit` — bounded per level |
| `stat` | | `path` (or virtual `archive.zip!/member`, fenced through the outer `.zip`), answered from the source |
| `usage` | | `path`, `top` → what a subtree weighs; hard links charged `disk / links` per name |
| `coverage` | | `path` → what the index holds of that folder, which is what its `usage` did not weigh: `held` (inside an indexed root), else the `roots` at or below it; `scope`, the rule leaving the folder itself out; `inside`, the left-out folders found in it by name, each with its `rule` and whether an allow rule keeps it `partly`; `names`, the folder names left out at any depth. Asks the disk a `stat` a rule, which is why `usage` does not carry it |
| `explain` | | `query`, `cursor` → the sentence, the coloured spans, completions — without running it |
| `duplicates` | | `under`, `min_size`, `read_budget`, `top` → same-size groups and how many were **read** and proved identical |
| `copies` | | `path`, `size`, `read` → the other indexed files sharing `size` (answered via `Index::shared_sizes` / `Index::scan`, fenced through `stat`), and with `read` whether each holds the same bytes |
| `grep` | | `query`, `pattern` (in `text` mode supports `;`/`\|` OR, space AND, `!term` NOT, `"phrase"`, `~word` the word or one with as many mistakes as `fuzzy:` forgives a word that long, misspelt only where a word begins; `\~` or `"~"` is a tilde), `mode` (`text`/`regex`/`hex`, where `??` is any byte and a leading `^` the file's first byte), `exact_case`, `binary`, `markup` (a DOCX, XLSX, ODT or UDF searched as the XML it is, tags included, not as the text it shows), `sort`, `descending`, `offset`, `top`, `hits`, `read_budget`, `max_size`, `timeout_ms` → the files of the query that hold the pattern, in `sort` order, each with `meta`, `kind` and the lines it is on; what was left unread and why (`binary`, `too_big`, `unreadable`, `header_only` — pictures, sound, video, disk images, read only for `hex` — `no_reader` — PDF and legacy Office, until they have one — `locked`, `offline`: cloud placeholders and files on FUSE mounts that fetch from elsewhere (rclone, sshfs, cloud drives; not `fuseblk`), which reading would download, `no_text`: documents that opened and hold no text, and `broken`: documents that would not open); `rate_mib` caps how fast it reads, and past its first batch a reading runs at the lowest disk and CPU priority; `next`, the `offset` to go on from when it stopped short |
| `sources`, `status`, `stats`, `syntax`, `places`, `rules` | | facts, never sentences; `status.asking` counts the disks waiting to be asked about |
| `volumes` | | every disk `scour-volumes` finds, each with its state: `auto`, `chosen`, `configured`, `off`, `asking`, `later`, `manual`; a disk's `free` bytes are read when the answer is made, not when the disk was found |
| `choose` | ✓ | `volume`, `index` → a yes or a lasting no; kept in the settings as `volumes_on` / `volumes_off` |
| `postpone` | ✓ | `volume` (a disk's id) → not asked about again until the service starts again |
| `settings` / `set-settings` | ✓ | what a person chose — columns, widths, sort, language, layout, `system_icons`, which face opens, reading caps (`content_max_mb`, `database_max_mb`, `zip_preview_max_mb` — default 16 MiB, above which `.zip` member preview returns `too_large` without unpacking), and how words are read: `accents_exact`, `typos` (`""` offers, `always`, `off`), and `reach`, whose files a search shows (`""` the whole system, `mine` one's own). A change names only what it touches |
| `await` | | `since`, `timeout_ms` → a `Status` when the index would answer differently. One blocked thread instead of a poll; also what tells the service somebody is looking |
| `thumbnails` | ✓ | `files`, optional `size` → starts the desktop's own thumbnailers, at most four at once — bounded here because the bound is the machine's |
| `texts` | | → whether documents' text is kept (`on`), where (`dir`), `max_mb`, `documents`, `no_text`, `failed`, `disk`, `dead`, and `reader` — false when no `scour-extractor` is installed |
| `forget-texts` | ✓ | every kept text forgotten; the next search reads the documents again |
| `reread` | | `from_start` → the reading of the last `content:` query goes on from where it stopped, or is forgotten and begun again; a `search` of such a query carries `reading` (`files`; `stage`: `running` / `paused` / `done`; and `unread`, the candidates not read for their words and why: `too_big`, `unreadable`, `no_reader`, `locked`, `offline`, `no_text`, `broken` — which every face says beside the files read — and `binary`, `media`, which none does) |
| `rescan`, `maintain`, `shutdown` | ✓ | `maintain` is `flush` / `idle` / `compact` / `rebuild` |

`took_us` covers parsing, cache lookup, the index call and folder-size
enrichment; not transport or rendering.

**The service reads the words, not the face.** Every request that takes a
query is parsed by the engine under the settings above, so a search, its
facets, its export and its sentence read back agree: accents are set aside
unless a term carries one or `accents_exact` is on, and `typos: always`
forgives every plain word as `fuzzy:` would.

**One's own files, or the whole system.** The index holds every file either
way; `reach: mine` adds the term `mine:` to a query, and nothing is indexed
again. Whose a file is comes from its path alone (`scour_core::own`), so it is
the same for one disk on Linux, Windows, a Mac and Android: not one's own are
the system's folders, hidden files, programs' data and caches, the inside of
an application or a photo library, and what builds and package managers make.
A name that could be a person's is a person's. A query that says whose files
it is about is left as it is: `mine:`, `!mine:`, `all:`, or a folder of the
system's in `under:`, `parent:` or an absolute path. `usage` without a query
weighs everything, and the sentence read back is of the words typed.

### Command line — `scour`

A client only. On the bare form everything after the query is the query, flags
included; `-n` and `-s` go before it. `--json` prints the protocol type as the
service sent it; `--socket` picks another service. `where`, `mcp-config` and
`hotkey` reach no service: `hotkey` asks the desktop itself — GNOME's or KDE's
settings, the Start menu shortcut's own key on Windows (two of Ctrl, Alt and
Shift; never the Windows key), a file the service reads on a Mac. `words` says how a search reads its words, and
`words --accents ignore|exact --typos off|offer|always` changes it for every
face. `reach` says whose files a search shows and `reach mine|all` changes it,
also for every face. At a terminal five rows are shown, into a pipe forty,
and the summary says how to get more. At a terminal `du` and `facets` draw their
shares as bars — `scour-chart`'s numbers, the palette's colours, plain under
`NO_COLOR`; the age legend names every band over a percent that the terminal's
width holds, smallest dropped first, and never wraps. Into a pipe each prints
the same table it always did.

`grep PATTERN [QUERY]` reads files: the query picks them from the index and
`scour-grep` reads only those, each disk on as many threads as `surefoot` says
it bears — the walk asks the same question — and the disks side by side. It
is bounded like everything else: `-n` files, `--budget-mb`, `--seconds`, and a
`--from` to go on with. What it finds goes to standard output, the tally and
what it skipped to standard error. A space in a phrase matches any run of
blanks and line breaks, no-break and typographic spaces included. An
`--regex` is read a line at a time: no find goes past its line, `$` is before
`\r\n` as well as `\n`, `^` after a byte-order mark, and UTF-16 and Windows-1254
text is read as its characters; `\n` in one is refused. `~word`
also finds the word a letter wrong, missing, extra or swapped, by the rule of
`fuzzy:`; the engine hands `scour-grep` that rule, which knows nothing of it.

`texts` says what documents' text is kept; `texts --clear` forgets it, and
`--keep on|off`, `--max-mb N`, `--dir PATH`, `--ahead on|off` change the
settings `texts_off`, `texts_max_mb`, `texts_dir`, `texts_ahead` for every
face. A `texts_dir` gets a `scour-texts` folder of the cache's own inside it,
and a folder holding anything but a cache is never opened as one.
`texts_ahead`, off unless chosen, reads documents before they are
asked for once nobody has searched for five minutes and the load is under a
quarter of the cores: a background reading that gives way from its first
file, paced at 4 MiB/s, a minute at a time.

### MCP — `scour-mcp`

Read-only tools, all bounded, and each says when it was cut. Mutating requests
are refused in the one `ask` every tool goes through — `Request::is_mutating`
— not merely left off the list. An answer about a folder says what of it the
index does not hold: `scour_disk_usage` puts `coverage` beside `usage`, and a
folder left out by a rule or outside every root is answered with that, never
with `0 B`; `scour_sources` names the rules. It also says which disk the
numbers are on and how much of it is free (`volumes`), gives each disk its
share when another is mounted inside the folder, and says how far behind the
index is (`status`). `scour du` says the first of these on stderr. Its queries
are of the whole system whatever `reach` is: what a person's windows show does
not change what an agent is told, and `mine:` in a query asks for less.

The window, the page and the terminal say the same beside a folder's weight —
the report's disk line and its "not weighed" note, the folder preview's "not
counted" — from one set of words and rules, `scour_ui::weighed`; the page asks
its server for them (`/api/weighed`) rather than deciding again in script.

### Browser — `scour-web`

One page and its JSON routes; no framework, no async runtime. **127.0.0.1
only**, a token per run, `Origin` checked, `GET` reads and `POST` acts. The
peer, the token and the origin are checked before a body is read; a request has
ten seconds for each part, and 128 connections are held at once.
`/api/open` runs executables through the index's own `stat` fence; `--no-run`
reveals the folder instead, `--no-launch` removes launching routes (`/api/open`,
`/api/pick-folder`), `--no-preview` removes `/api/preview`, `/api/grep`, and
content-reading comparisons on `/api/copies` and `/api/duplicates`, and
`--no-thumbnails` removes `/api/thumb`. `maintain` is not routed.

### Window — `scour-gui`, terminal — `scour-tui`

Faces like the CLI: no index, no engine. The window never waits — every call is
on a worker lane and comes back as an event; a stale answer is dropped by its
generation, never drawn. Neither parses queries: what a term means is
`explain`'s answer, with three narrow exceptions — `terms_of` (which words to
highlight), `scour_query::without` (a rail dropping its own term) and
`scour_ui::lens` (which term the caret is in, which lens that opens, and the
term a choice writes in its place — never what any term means).

The query bar is the same in both: filters drawn as capsules over the text
itself, up to three lines, the lens under the term with each choice's count
(`count`, `facets`, `usage`, `volumes`, `sources`), `:` or Ctrl+Space for the filters a
query can take, and, when nothing is found, each filter left out on its own.
A quote or `(` typed where a term begins comes with its closer, goes round a
selection, and an empty pair goes with one Backspace (`scour_ui::pairs`; the
page's copy is checked against it).
The window draws its own lines (`scour_ui::wrap`) over an invisible one-line
`TextInput`; the page wraps a text area and colours a layer under it.

A face that finds nothing listening starts `scourd` through `scour-launch`:
beside its own binary, then on `PATH`, detached, once per process, output to
`scourd.log` in the state directory. `SCOUR_NO_AUTOSTART=1` turns it off. The
CLI never starts anything. The crate depends on nothing of Scour's; whether
something listens is a function the face passes in.

### Service — `scourd`

`src/wire.rs` names the concrete index and source; nothing else does. The
sources are `config.toml`'s when a person wrote any; otherwise every disk
`scour-volumes` finds — built-in ones without asking, plugged-in and network
ones once chosen, a CD or DVD (kind `optical`) only when the `optical`
setting says `ask` or `always` — each leaving the others' roots under its own alone, and
a disk's source every other disk mounted inside it (`src/disks.rs`). When
nothing was written and the home folder sits inside an indexed disk, it is
the `home` source it always was, and the system disk around it is walked no
oftener than every ten minutes when nothing watches it. A source is watched
by `fanotify` only if each of its roots is on a filesystem the helper marked
(`/proc/self/fdinfo`); a disk mounted later, or on a network, is polled. A path
rule over a whole source is not that source's rule: `/run` stays skipped and
a stick under `/run/media` is still walked. A disk that comes or goes, or an
answer about one, replaces the engine in place over the same index
(`src/live.rs`): the old one stops first, only new sources are walked unless
a walk was cut short, a source no longer planned loses its rows, and the
revision count goes on. On a Mac a start
reads on from the last run in the system's own record of changes and walks only
when that cannot be trusted. Change
feeds are hints: every source gets a full reconciliation pass — a watched
one daily, once the machine is quiet, with one thread
(`watched_reconcile_interval_secs`, default 86400); an unwatched one
`reconcile_interval_secs`, default 1800; one with neither a watch nor a pulse
`poll_interval_secs`, default 60 — resting at least twenty times the previous
pass's cost. The privileged `scour-watch` helper places the
`fanotify` marks, drops privilege and execs the daemon — one
`scour@<user>.service` instance per account, its roots in
`/etc/scour/<user>.conf`, its socket in that account's runtime directory.

What a question brought into memory — the index's pages, the folder table —
is given back a minute after the last one, or as the `memory` setting says. A
face that waits with `await` reads its page again whenever the index moves;
while one does, the release says so (`Index::release_memory(in_use)`) and the
index keeps the tables that page asks for.
