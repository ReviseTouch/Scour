# Scour — how it is put together

This document describes where each part of Scour lives and where a new part
belongs. The reasoning behind individual decisions is in the code; this is the
map.

The governing rule: every crate does one complete job, and crates are joined
by data and contracts rather than by call chains.

---

## 1. At a glance

```
        ┌──────────┐   ┌──────────┐   ┌──────────┐   ┌──────────┐
        │   page   │   │  window  │   │ terminal │   │ command  │   ← four faces
        │scour-web │   │scour-gui │   │scour-tui │   │  scour   │
        └────┬─────┘   └────┬─────┘   └────┬─────┘   └────┬─────┘
             └──────────────┴───────┬──────┴──────────────┘
                                    │  one socket, one protocol
                              ┌─────▼──────┐
                              │  scourd    │   ← the only writer, the only decider
                              └─────┬──────┘
                    ┌───────────────┼───────────────┐
             ┌──────▼─────┐  ┌──────▼──────┐  ┌─────▼──────┐
             │scour-engine│  │scour-index- │  │scour-source│
             │  (search)  │  │   native    │  │   -fs      │
             └────────────┘  └─────────────┘  └────────────┘
```

Four faces, **not four programs**. All of them talk to the same service over
the same socket and get the same answer. What differs is only the drawing.

---

## 2. Layers, and the rule

Dependencies flow downwards and **never** upwards.

| layer | crate | knows | does not know |
|---|---|---|---|
| **data** | `scour-core` | what a row, a query and an error are | filesystems, sockets, interfaces |
| **language** | `scour-query` | how to read what was typed | how the index is stored |
| **storage** | `scour-index-native` | columns, trigrams, the directory table | where a query came from |
| **search** | `scour-engine` | which rows answer, in what order | who is asking |
| **source** | `scour-source-fs`, `scour-watch` | walking and watching the filesystem | the inside of the index |
| **formats** | `scour-formats` | what is done with a file, by its extension: shown how, pages made, flowing, words read where, and what it is inside a zip — one row each | everything else: a table with no dependencies |
| **releases** | `scour-update`, linked by `scourd` alone | whether a newer release is out: GitHub's list asked through the system's `curl`, versions ordered as semantic versioning orders them | everything else: it downloads nothing |
| **reading files** | `scour-grep`, `scour-extract`, `scour-preview`, `scour-textcache`, `scour-tags` | what is inside a file, under bounds; documents' text kept; what a sound or video says of itself | Scour: paths in, text out |
| **document readers** | `scour-doctext` and the `scour-mesh` it draws 3D models with, linked by `apps/scour-extractor` alone | PDF, legacy Office, e-mail: bytes in, text out; a word processor's document as it flows; a model's triangles, measured and drawn | files, the service; it runs in a process the service may kill |
| **showing files** | `scour-show`, the one door of `crates/preview`, linked by the window and the page alone | which reader, decoder, player or thumbnail shows a file, as pixels for a window and as bytes or PNGs for a browser | Scour: a file and a machine in, a picture out |
| **flowing documents** | `scour-flow` | a word processor's document as paragraphs, tables and pictures, a spreadsheet's as sheets with their numbers' formats, a presentation's as slide cards, and their drawing as HTML | files and formats: `serde` alone, filled by the extractor, drawn by the faces |
| **transport** | `scour-proto`, `scour-ipc` | the shape of a question and an answer, framing | what either means |
| **client** | `scour-client` | a held connection, a service started when none answers, the requests whose wording is a decision | what a face draws, and which of its answers is stale |
| **shared presentation** | `scour-ui`, `scour-page`, `scour-i18n`, `scour-settings`, `scour-places`, `scour-volumes`, `scour-thumbs` | every question all faces must answer the same way | drawing tools |
| **faces** | `scour-web`, `scour-gui`, `scour-tui`, `scour` | drawing, keys, the pointer | the index, the filesystem, the engine |

**A face never links the engine.** All four learn everything they know over
the socket. `apps/scourd/tests/layers.rs` fails the build when one does, and
when a face reaches past `scour-show`, the service plays a film, or anything
but the extractor links a document reader. That is where the loose coupling lives: between the faces and the
service.

---

## 3. Shared presentation

Anything that all interfaces must answer identically is written once, in a
shared crate:

| crate | decides | why there |
|---|---|---|
| `scour-ui::format` | `5.356.281`, `1,44 MiB`, `2026-08-13 00:49`, the six age bands | punctuation belongs to the **language**, not the platform: an English window on a Turkish desktop prints `5,356,281` |
| `scour-ui::path` | leaf, folder, breadcrumb steps | three faces were cutting paths three different ways |
| `scour-ui::query` | how a pressed filter joins the typed text, and how pressing it again clears it | "one filter, appended" is a language rule, not a drawing rule |
| `scour-ui` (palette, columns, bands, kind colours) | `#111113`, the twelve columns and their widths, the time bands | CSS and `.slint` held two copies, and the focus colour had already drifted |
| `scour-ui::faces` | what each face has | §5 |
| `scour-page` | pages of 200 rows, an LRU of 32, an answer written at the offset *it* names, when a short page is the end | the paging rules; each was once wrong in one interface |
| `scour-settings` | columns and their order, widths, language, layout, **which face opens**, skip rules | the four faces' shared memory; `config.toml` stays the file written by hand |
| `scour-i18n` | the catalogue, and the **order of languages**: chosen → `config.toml` → desktop → English | `.po` files; English msgids in code. The order is written once, in `choose()` |
| `scour-places` | the desktop's own folders, which volumes record reads | a question about the machine, not about the index |
| `scour-volumes` | which disks the machine has, and whether each is the system's, built in, plugged in or on a network | the service decides what to index from it and the faces draw it; macOS answers nothing yet |
| `scour-thumbs` | where the thumbnail cache is, which kinds are never worth a look, who may make one | the one rule that says which row earns four `stat`s; the page and the window ask the same question |

Anything needed by two interfaces belongs here.

The same rule holds for paths: `Config::state_dir()` says where settings are.
It was written in three places once — service, window, terminal — and the day
one of them drifted, a language chosen in one face would vanish from the other.

And for words: every word a face shows comes from the catalogue. The terminal
has a test that reads its own source and looks up every msgid handed to
`say(...)` in the Turkish catalogue, because a hand-kept list of msgids is
correct on the day it is written.

---

## 4. The service: the only writer

`scourd` is the one process that writes the index; the faces only read and ask.

- **Three lanes.** `scour-ipc` carries one call at a time and `scourd` opens a
  thread per connection. So every face holds several connections: the one a
  keystroke waits on (search), the one that can wait (facets, rules, CSV), and
  the **long poll** (has the index moved) — the last holds its connection for
  thirty seconds and has to be on a lane of its own.
- **Searches hold no lock.** A search takes a snapshot of the segments and
  lets go; a commit or a fold publishes beside it. A client that stops
  reading its answer keeps its own connection waiting and nothing else.
- **A search decides a block at a time.** A segment's rows lie in blocks of
  thirty-two, and which of a block match is thirty-two bits, narrowed by each
  condition in turn (`search/sieve.rs`): a column is unpacked once for the
  block, a term looked for once in its names as one string (`search/cut.rs`).
  Counts, facets, folder sizes and a deep page's bitmap go the same way, long
  walks in stretches shared among threads (`parts.rs`).
- **A page ends the walk for it.** `search/walk.rs` reads the first blocks on
  one thread and shares the rest: each thread (`thread.rs`) holds a page of its
  own (`page.rs`) that ends no later than the first one's, and a block or a
  folder that cannot be on it is not opened. By number the blocks go best first
  by the least and most each holds; by path a folder is refused by its number,
  the table being in the order of its paths (`paths.rs`). By name, extension or
  path the order a segment keeps is read first, for as long as that is the
  shorter way (`stream.rs`).
- **A disk waits for itself alone.** Each source is walked and watched on
  lanes of its own (`scour-engine/src/engine`), so one that stops answering
  keeps its rows as they were while the others go on.
- **A Mac's start reads on.** `scour-source-fs/src/fsevents.rs` keeps how far
  it has read in the system's record of changes, beside the index and only
  once the index holds what came before it (`Source::walked` says a walk
  ended). The next start is told what changed meanwhile and walks only if the
  record is another one, was cut, or the last whole walk is too old. What macOS
  could not pass on in time, as in a build, is read from the same record by a
  second stream beside the first (`fsevents/again.rs`), without a walk.
- **A fold is a merge, written as it goes.** `index/merge.rs` hands `build_into`
  the old segments' live rows in the new one's order, as names, digests and
  numbers (`Rows`), without a path or an entry made of any; keys are sorted
  eight bytes at a time as numbers (`keyed.rs`). Each of the segment's files is
  handed over when it is whole, and `Live::build` writes it before the next.
- **A commit waits for order, not for the platter.** Files reach the disk before
  the one that names them (`durable.rs`): on a Mac by a barrier, where a full
  flush empties the drive's cache for everybody. A power cut may cost the last
  moments, and with them the position written after them: the next start hears
  them again. What is the person's own — the trash, the list of sources — is
  flushed in full.
- **Generations.** Every search carries a number; a stale answer is never
  drawn. A slow answer to `re` landing on top of a fast answer to `rapor` is
  the worst thing a search box can do.
- **The answer carries the offset.** A page is written at the offset the
  **answer** names, not the one that was asked for.
- **Reading files is not the index's job.** What is inside a file is read
  when it is asked for. The engine asks the index which files, in the order
  wanted, and hands them to `scour-grep`, which knows nothing of Scour: paths
  and a pattern in, lines out. What is inside a ZIP-based document — its
  directory, an entry inflated, its XML made plain — is `scour-extract`'s,
  which the preview reads a document's text with too: one reader, so a new
  format is added once and both search and preview have it. It asks `surefoot` what each root stands on, as
  the walk does, and reads a spinning disk on one thread (a large set where each
  file lies on the platter, by `FIEMAP`, on Linux; by path elsewhere), a solid one on half the cores up to sixteen (on a
  Mac more join, up to sixteen, while those reading wait for the disk), a network one on
  eight, an unnamed one on four; a FUSE or ZFS volume on four at most. A disk that
  says it spins is asked again, on Linux, before a large read: flash behind a
  USB bridge says so too, and is read by two. Those answers, the order, and NTFS
  read raw from its bytes are `surefoot`'s (0.2: `probe`, `order`, `settle`,
  `ntfs`); `scour-grep` keeps what a search makes of them — the lanes, the
  budget, the raw read's plan on Windows.
- **An NTFS volume may be read raw.** Where the process may open `\\.\X:` —
  the Windows service — a spinning disk's large set is read from the volume
  itself (`scour-grep/src/raw`): places from the MFT, read once, the files'
  clusters in platter order 32 requests deep, no file opened. Only what the
  normal way would answer: the asker's token checked against each file's
  descriptor in `$Secure`, files the change journal says changed in the last
  five minutes or during the read left to the normal way, and every file
  found to hold the pattern read again the normal way — the raw read only
  says what is not there.
- **A search leaves nothing in the page cache that it brought there.** A
  file read once for a pattern is not read again soon, and a gigabyte of
  PDFs would push out what the desktop is using. On Linux a file whose first
  page was not cached when it was opened (`mincore`) has its pages let go
  when it has been read (`scour-grep/src/pages.rs`); one that was cached is
  somebody's and is left. Windows opens with `FILE_FLAG_SEQUENTIAL_SCAN`,
  and the raw NTFS read bypasses the cache. What is kept is Scour's own:
  a document's text, a film's subtitle lines.
- **A sound or a video is read for its tags, not its body.** The index's
  kind says which files they are; `scour-tags` reads their title, artist,
  album, genre, comment and lyrics from the container — ID3, FLAC's blocks,
  Ogg's comments, MP4's items, Matroska's tags, RIFF's INFO — in about a
  millisecond, and those lines are what `content:` searches. Turkish that
  went through Latin-1 on its way into a tag is mended there. The words are
  kept with the documents' texts, so the next search does not open the file;
  the file's size is no bound, its body never being read. Pictures and disk
  images are still passed by. Nothing of a song is read while the index is
  walked: a millisecond a file is seconds on a walk.
- **Databases are read when a search asks for them** (`databases`, the DB
  flag; off, they are the binary files they are). The format table names
  them (`database`); a SQLite file is known by its first bytes whatever its
  name. SQLite and dBase are read by their rows
  (`scour_extract::database_words_of_file`, `dbase_words`) — no library, the
  documented formats — one row a line, `table · column: value`, so a find is
  shown with where it is; any other kind (Access, MySQL's files, Berkeley DB,
  LevelDB, SQL Server, …) by the runs of text in it, UTF-8, Windows-1254 and
  UTF-16 (`scour_extract::strings`). A database is read through, a page or a
  chunk at a time, never held, up to `Settings::database_max_mb` (1 GB unless
  chosen). Their words are kept as a document's are, and looked for before
  the file is opened. The preview draws SQLite and dBase tables as sheets.
- **A film's subtitles are read where its cues point, once.** A Matroska
  muxer indexes every subtitle block: its time, its cluster, its place in the
  cluster. `scour_tags::subtitles` reads those places and not the film — a
  few thousand small reads, 32 in flight and the near ones merged, a few
  megabytes of a film's gigabytes — and the lines are kept with the
  documents' texts (`Texts::keep`), so the next search does not open the
  film. A film not kept is read only on a disk that answers small reads
  quickly; on a spinning or a network one, only what is kept is searched.
- **Documents it cannot stream go to another process.** PDF, `.doc`, `.xls`,
  `.ppt` and `.eml` are handed to `scour_grep::Texts`, which `scourd` answers
  (`src/documents.rs`): their text kept in `scour-textcache` (zstd blocks,
  keyed by path, size and time to the nanosecond, in a folder of its own
  that a folder of somebody's files is never taken for), and read on a miss by `scour-extractor`
  processes — 30 s and 2 GiB each, killed and started again when one dies or
  hangs, ended after 20 s idle. A PDF is read for at most 5 s: the pages
  read by then are its words, so no one file holds a search. A file larger
  than `Settings::content_max_mb` (64 MB unless chosen; 128, 256 or 512 can
  be) is not read for its words: the engine holds the bound
  (`Engine::read_files_up_to`), and a face asks with `max_size` zero to
  leave it to the service. A song or a film is not bound by it. With
  `Settings::texts_ahead` on (off unless chosen), `scourd/src/documents/ahead.rs`
  reads documents, songs and films ahead while nobody searches and the
  machine is quiet, at the lowest priority, and keeps their words. The reading thread opens the file itself,
  under the asker's identity, and pipes its bytes over: the extractor opens
  nothing, and gives up the means to before its first document
  (`scour-extractor/src/confine.rs`: a sandbox profile on macOS, a seccomp
  filter on Linux, a job of one process on Windows) — no file, no connection,
  no other program. A kept text is used only after a `stat` says the file is unchanged
  and `access` says the asker may read it.
- **`content:` is a search like any other, answered as it is read.** A term
  standing alone is taken out of the query; the rest names the candidates and
  a thread of its own reads them (`scour-engine/src/content.rs`). A page is
  what has been found so far, `capped` until every candidate is read, and the
  revision moves as rows arrive — so a face waiting on `await` asks again and
  its list grows, with nothing in the face written for it. The reading goes
  on for fifteen seconds past what was asked for, and again when a later page
  is. `!content:` and `a | content:` are still refused; the rail counts the
  candidates, not the finds.
- **Where an index of contents would join.** `holding()` in
  `scour-engine/src/content.rs` is the one place a batch of candidate rows
  becomes the rows whose files hold the pattern. An index of contents answers
  that question first and leaves to the read-through what it cannot; its
  trait belongs in `scour-core` and its concrete type is named only in
  `scourd/src/wire.rs`. Nothing implements one yet, so no trait is written.
- **A newer release.** Unless `Settings::updates_off` says not to,
  `scourd/src/update.rs` asks GitHub's list of releases once a
  day through `scour-update`: by the system's own `curl`, so the system's
  certificates and proxy apply, with the program's name and version as its
  only words. The answer is kept in the state folder (`update.json`), so a
  restarted service does not ask again, and a release newer than the running
  one goes into `Status::newer` and `newer_url`; every face draws it and
  opens the page, which is made from the tag and never taken from the
  answer. Nothing is downloaded or installed. It is the one request Scour
  makes to the internet.

---

## 5. What the faces have: the chart is in the code

`scour-ui::faces` holds every feature and its state in all four faces;
`scour features` prints it:

```
feature         page          window        terminal      command line
search          yes           yes           yes           yes
language        yes           yes           yes           yes
thumbnails      yes           no            no            —
```

`no` and `—` differ: one is "not yet", the other "cannot be there" (thumbnails
on a command line). Both have to say **why** — a test checks that.

**A new feature starts by adding a row to the chart.** A face that lags stays
there as `no`; nothing goes quietly missing. A document can go stale; the code
cannot.

---

## 6. The faces: what each does for itself

| face | drawing | its own |
|---|---|---|
| **page** (`scour-web`) | HTML/CSS/JS in parts under `src/page/`, joined by `build.rs` into one document the bridge serves | runs in a browser; `POST` routes are fenced by a token, the origin and `--no-launch` |
| **window** (`scour-gui`) | Slint, software renderer; `ui/` holds the window and its parts (`settings.slint`, `menu.slint`, `report.slint`, `widgets.slint`, `types.slint`) | the model is built once and updated in place; every callback is bound in `src/wiring/`, a file a section, and an answer from the service is drawn by `apply` or `src/answers.rs` |
| **terminal** (`scour-tui`) | ratatui, immediate mode | `--once`, `--press`, `--click`: the only way to check the screen and a click |
| **command line** (`scour`) | text and `--json` | one question, one answer; no paging |

The common rule: **the place that draws and the place that hits use the same
arithmetic.** The window lost two days to breaking it (a panel drawn in one
place and tested in another); in the terminal `spot_at` and `draw` share their
constants.

---

## 7. Checking tools

A screenshot does not verify an interface; a trace and a synthetic event do.

| tool | what it does |
|---|---|
| `SCOUR_GUI_SNAP=/x.png` | the window photographs itself |
| `SCOUR_GUI_QUERY/PANEL/SCROLL/CLICK/HOVER/RESIZE` | puts the window in a state, sends a synthetic event |
| `SCOUR_GUI_KEY_WINDOW=1` | drawn as the window in front (a Mac never fronts a harness's window) |
| `SCOUR_GUI_FRAME_PNG=/x.png` | with `SNAP`, a Mac's whole native frame, traffic lights included |
| `scour-gui --socket /x.sock` | a window beside the one in use: on a Mac it leaves that one the key, and ends when it is closed |
| `scour-tui --once WxH` | prints the frame **as text** |
| `scour-tui --press`, `--click` | presses a key, a point |
| `SCOUR_TUI_TRACE=/tmp/log` | writes what happened to a file (not the screen) |
| `scripts/tuishot` | photographs a terminal program without a screen: a pseudo-terminal, the ANSI replayed, drawn by a browser |
| `scripts/bench` | nine queries, the service's CPU/RSS, the terminal's first frame |
| `scripts/alike` | random queries of every kind asked of two builds: what they answer otherwise, and what they cost |
| `scripts/burst-cost` | what bursts of new files cost a service of its own, and when it has found them |
| `scripts/fsevents-record` | what macOS drops for a listener in a burst, and what its record gives back |
| `examples/*.rs` (index) | `rankcheck`, `reachcost`, `pathcost` — measure before claiming |
| `tests/smoke.rs` (index) | every query shape against **brute force** |

The measuring rule is at the top of `docs/MEASUREMENTS.md`: run two binaries
**alternately**; never compare a morning against an afternoon.

---

## 8. Adding something

1. Add the row to `scour-ui::faces` — with its state in all four faces.
2. Where does the meaning belong? Needed by two faces: the shared crate. A
   drawing peculiar to one face: that face.
3. If the service has to answer, add the question and answer to `scour-proto`
   — fields `#[serde(default)]`, so an old client can read a new answer.
4. If there is a measurable claim, measure first (`examples/`, `scripts/bench`)
   and write it to `docs/MEASUREMENTS.md` with the command.
5. If there is a correctness claim, compare against brute force.

**A new file format is a row in `scour-formats`** (`crates/preview/scour-formats/src/table.rs`):
whether the preview draws or streams it and under what type, whether its pages
are made, whether it flows, where its words are read, what it is inside a zip,
and whether thumbnailers are asked for it. The preview, the flow, the document
readers, the content search, the thumbnails and `scour-show` all ask the table;
`scour formats` prints it. What a format needs beyond that is a reader, and
only that is code: in `scour-preview` when it draws, in `scour-doctext` when
it reads a document. `scour-show` hands it to the window and the page, and
neither is touched. What a file *is* for a search (`kind:`) stays in
`scour-core`'s kind table.

---

## 9. Where to start reading

- **What it does:** `README.md`, then `scour features`.
- **The language:** `crates/scour-query/src/syntax.rs` — the reference itself.
- **A query's path:** `apps/scourd/src/handle.rs` → `scour-engine` →
  `scour-index-native/src/search.rs`.
- **A face's path:** `apps/scour-tui/src/main.rs` is the shortest, and its loop
  is explained at the top.
- **Why it is this way:** `docs/MEASUREMENTS.md`.

---

## 10. The preview panel — a third column

Beside the list, showing the selected row. **A mode, not a glance**: it stays
open and follows wherever the arrows go — Everything's preview pane. The window
and the page draw the same panel:

| | from |
|---|---|
| which facts, in what order | `scour_ui::preview::FACTS` — the labels are the column headings' own msgids |
| width and its limits | `scour_ui::preview::PANEL_WIDE/MIN/MAX` |
| *what* the file is | the service (`Request::Preview`) — the decision needs the file's first eight kilobytes |
| the facts | the service (`Request::Stat`) — four of them are in no column |
| whether it is open | `Settings::preview` — a panel pinned in one face opens in the other |

**Made full**, in the window, by its ⤢ or F11: the same panel over the whole
window, 24 px in from its edges, the rest dimmed; Escape, F11 or a press on
the dimmed part puts it back. It is one panel drawn from outside the row
(`peek-slot` holds its place there), so nothing is drawn twice. The keys stay
with the query, so the arrows still move through the list behind it and the
preview follows. What is a picture — a photo, a page, a cover, a film's
frames — is asked for again at the window's size (`peeking::shot_px`, at
most 2048 a side; a playing film reopened at most 1920 where it was); text
is not read again.

**Two halves, one place.** `crates/preview` holds everything that shows a file.
What the service says of one is `scour_preview::answer`: its words, whether it
flows, opens or plays, never a plugin and never a picture; documents are read
through an interface (`answer::Documents`) that `scourd` fills with the
extractor's process. What a face makes of that answer is `scour-show`:

| | for |
|---|---|
| `page` | a browser, which draws much itself: what a file is sent as, and its bytes, pages or picture |
| `panel`, `picture` | a window: words, pages, a picture or folders, whether a thumbnail is worth asking for, and the pixels |
| `tile` | a file's small picture in a list, chosen without opening the file |
| `pages`, `media`, `thumbs`, `flow`, `member` | pages one at a time, the player, the desktop's thumbnails and icons, documents that flow, files in archives |

The window and the page differ only where what they draw with does: a browser
draws AVIF, PDFs and its own pictures from their bytes, a window is handed
pixels. The terminal shows the service's words and draws nothing, so it does
not link the door.

**What is shown of a file**, decided once, by `scour_preview::shape_of` in the
service (`Request::Preview`), from the format table (`scour formats` prints
it), and drawn by each face as it can. This table is the rule; `scour-preview`'s
tests check that it names every extension the code draws.

| file | shown as | where it depends on the machine |
|---|---|---|
| a folder | its facts | — |
| png apng jpg jpeg jfif jfi jif jpe mpo gif webp avif bmp ico svg | the picture, thumbnail first | the window decodes png apng jpg jpeg jfif jfi jif jpe mpo gif webp bmp ico itself, draws svg and svgz at the size asked (resvg, its text in the system's fonts; `scour_preview::pages`), and decodes avif via `scour_preview::picture`; the page leaves avif and apng to the browser |
| tif tiff geotiff | its pages when more than one, else the picture (`scour_preview::pages` and `scour_preview::picture`: the `tiff` crate, bilevel scans and faxes, palette, grey, RGB, CMYK, BigTIFF) | — |
| pdf | its pages | the window draws them with CoreGraphics (macOS), `Windows.Data.Pdf` (Windows) or the first of Poppler, MuPDF, Ghostscript on the path (Linux); with none, its text. The page leaves a PDF to the browser |
| ai ait | Illustrator's document since version 9 is a PDF under its own name: its pages, as a PDF's; an older one, PostScript, the preview it keeps (`picture`) | as a PDF's |
| emf emz wmf wmz | a Windows metafile played as SVG (`scour-vector`: GDI's records — paths, text in the machine's fonts with Symbol's letters and Arabic shaped whole, bitmaps old and new, palettes, the mask and paint raster operations) and drawn by resvg, `emz` and `wmz` gunzipped first. EMF+ records are not read: a file only they draw shows what its GDI records hold | — |
| dxf | a CAD program's drawing seen from above (`scour-vector`'s `dxf`, text or binary): lines, arcs, curves, blocks, hatches, dimensions and text in their layers' colours on white, written as SVG and drawn by resvg; a few things lying far from the rest do not shrink it. Line types and solids are not drawn; the layout sheets only where there is no model | — |
| xps oxps | its pages, each written as SVG in this process (`scour-xps`: paths, brushes — solid, gradient, picture, drawing, tiled or not — clips, opacity masks, and text as the outlines of the fonts the document carries, obfuscated or not), kept with the Office PDFs and drawn by resvg; the page gets each from the bridge as a PNG | — |
| djvu djv | its pages, counted and measured from its own chunks, drawn by DjVuLibre's `ddjvu`; an index whose pages lie in files beside it is not drawn. The page gets each from the bridge as a PNG | `ddjvu` on the path; with none, its facts |
| chm | its topics in its table of contents' order, drawn as HTML is, with its pictures (`scour-doctext`'s own reader of the ITSS directory and its LZX decoder, checked byte for byte against chmlib); the pages in the language's code page where they are not UTF-8 | — |
| mp3 m4a m4b m4r aac oga ogg opus wav flac weba · mp4 m4v f4v webm ogv mov qt mkv mk3d | played | the page by the browser, which decides the codec. The window plays every file of the sound and video kinds by the system's own player (`scour-media`): GStreamer on Linux, opened by name when ▶ is first pressed, Media Foundation on Windows, AVFoundation on macOS; no codec is shipped. Only the window plays the rest of those kinds — aiff aifc wma ape wv tta mpc mka amr awb au caf dsf dff ra ac3 voc w64 · avi wmv asf flv 3gp 3g2 mpg mpeg vob m2ts mts rm rmvb divx dv mxf ogm wtv — and a file whose kind in the index is older than the build's, or whose first bytes alone say it plays (`scour_tags::media_of`): a `.ts` is a broadcast only when its bytes are one, and TypeScript otherwise. Paused until pressed (Ctrl+P), the thumbnail standing; a bar with the time, a track to press or drag, and the sound's switch. Above the bar what the file says of itself (`scour-tags`, read from the container's own headers — ID3, APE tags, Vorbis comments, MP4, Matroska, RIFF and Wave64, AIFF, CAF, ASF, FLV's metadata, the MPEG program tables and the first and last clock, DSD, RealMedia): a song's title, artist, album, year, codec and rate; a film's picture size, codec, length and the languages of its sound and subtitles. A song's cover stands where no thumbnail does, and its track is its waveform, decoded by the same system player after the row has been dwelt on for 350 ms (none past 20 minutes, none on macOS yet). A missing codec is named, and on Linux the desktop can be asked to install it |
| Word, Excel, PowerPoint (`office::is_office`), their macro-enabled files and templates (docm dotx dotm xlsm xltx xltm pptm potx potm ppsx ppsm · xlsb xlt pps) | its pages, where LibreOffice or Microsoft Office turns it into a PDF; else drawn by Scour (`office_view`: drawn) or its text | pages only on Windows and macOS: on Linux LibreOffice is never used, a document's seconds being no preview's |
| OpenDocument (odt ods odp), its templates (ott ots otp), its flat XML (fodt fods fodp) and OpenOffice.org 1's documents before it (sxw stw sxc stc sxi sti) | as Word, Excel and PowerPoint: its pages where a converter is, else drawn by Scour (`scour-doctext`'s own reader of `content.xml`) or its text | as Word's |
| md markdown · html htm xhtml · epub · eml emlx mht mhtml msg oft · ipynb | drawn by Scour as it reads (`scour-doctext`: pulldown-cmark; its own lenient HTML reader, never the page's markup or scripts nor what it hides; an e-book's chapters in its spine's order with its own pictures; a message's or saved web archive's — RFC 822, MHTML or Outlook's — sender, recipients, date, body and attachments; a notebook's cells with what they printed), or its text | — |
| rst · adoc asciidoc · org | drawn by Scour as it reads, each by its own reader in `scour-doctext` with pandoc's test documents as the reference (no pandoc run, none of its code): reStructuredText's titles by their adornment, lists, grid and simple tables (cells that span), literal blocks, footnotes and directives (Sphinx's as a signature over its body); AsciiDoc's header and attributes, delimited blocks, admonitions, nested and description lists, tables (spans, AsciiDoc cells, CSV) and inline macros; Org's headlines with their state and tags, lists by indent, tables, blocks and footnotes. Past 32 blocks deep, what is deeper is plain words | — |
| tex latex ltx · bib | drawn by Scour, read and not typeset: LaTeX's title from its preamble, sections, paragraphs, marks and font switches scoped to their groups, quotes and theorems, verbatim and listings, lists, `tabular` with `\multicolumn`, math as written, figures by their files and captions, footnotes at the end, the document's own `\newcommand`s (20,000 expansions at most), a command it does not know showing its last argument; BibTeX as a numbered list of references — authors, title, where, year — each key quietly under it. pandoc's `latex-reader.latex` the reference | — |
| dbk docbook · fb2 · nxml · opml | drawn by Scour from the XML (`scour-doctext`'s `xmlflow`: a light tree of local names, the DOCTYPE's own entities — never expanded into each other — and the declared encoding, Windows-1251 among them; then one walk with each format's table of what its elements are): DocBook's sections, info, lists, variable lists, code, admonitions, CALS and HTML tables, footnotes; FictionBook's title and author, sections, poems, epigraphs and the pictures it carries in base64; JATS's title, authors, abstract, sections, lists, figures, tables and references; OPML's outlines as nested lists, each note as Markdown. pandoc's readers' test documents the reference | — |
| typ | drawn by Scour: Typst's markup (headings, lists, terms, raw blocks, strong and emphasised words, math as written, links, references) and the element functions a document is made of (`#heading`, `#figure`, `#table` with its header and spans, `#quote`, `#link`, `#footnote`, the containers whose content shows), pandoc's `typst-reader.typ` the reference. Its code is not run — `#let`, `#set`, `#show` and what loops compute are not there | — |
| pod · texi texinfo txi | drawn by Scour: Perl's POD as `perlpod` describes it (what is around it is code and not shown; `=over` lists of bullets, numbers or terms; verbatim paragraphs; `=begin :name` regions as POD and `html` ones drawn; the formatting codes, nested, with `<< … >>`), pandoc's `pod-reader.pod` the reference; Texinfo as `makeinfo` lays it out for a reader (chapters and sections, examples, displays, quotations, itemized, enumerated and two-column tables, `@multitable`, `@deffn` and its kin as a signature over a body, the manual's own `@macro`s and `@set` values, footnotes at the end; what is for TeX, HTML or a menu passed over). A document's own macros are expanded 20,000 times at most | — |
| 1–9 1p 3p 3pm man mdoc, and the same gzipped (`ls.1.gz`) | a manual page drawn by Scour (`scour-doctext`'s reader of roff with the `man` and BSD's `mdoc` macros: the title line, sections, fonts, tagged paragraphs, indents, no-fill blocks, the page's own macros and strings, `tbl`'s tables), pandoc's `man-reader.man` the reference; only when its bytes are text and say they are roff — `libc.so.6` is a library and a `.1` that is a log is text. A file gzipped whole is unpacked in the service (up to 64 MB) and drawn as what is inside; a `.tar.gz` is listed | — |
| csv tsv | a sheet: RFC 4180's quoting, the separator the lines agree on, numbers to the right, a row of names as the heading | — |
| zip jar whl · tar cbt tgz taz gz · `.tar.xz` txz · `.tar.zst` tzst · `.tar.lz` tlz · rar cbr · 7z cb7 | what it holds, as a sheet of paths, sizes and dates, read in the service: a zip's central directory from its end, a tar's headers from its start (packed with gzip, xz, zstd or lzip, up to 256 MB unpacked — an `.xz` or `.zst` is a tar by its name, `a.tar.zst`, as one alone is a kernel module as often), a RAR's (4 or 5) headers block by block, a 7z's LZMA-packed header (`sevenz-rust2`); nothing unpacked to disk, and an archive whose names are encrypted lists nothing. An Arch or Alpine package's `.PKGINFO` is its facts, beside its files | — |
| apk aab aar apks xapk · ipa · appx appxbundle msix msixbundle · nupkg · vsix · xpi · war ear egg | an application's or a library's package: a zip, listed as one — and opened as one when it sits inside another | — |
| deb udeb · rpm | a package's facts — name, version, architecture, size, dependencies, description — and the files it installs: a Debian package's `ar` members unpacked as they are read (gzip, xz, zstd), an RPM's header read whole, its file list there and nothing unpacked | — |
| cab msu | a Windows cabinet's files, from its own entries, named in UTF-8 or the code page | — |
| iso | a CD or DVD image: its volume — name, publisher, dates, size, which machines it boots (El Torito) — and its tree: UDF's first, as a Windows installer keeps its files there, else Rock Ridge's, Joliet's or ISO 9660's names. A Blu-ray's metadata partition is not read | — |
| sqlite sqlite3 db | a sheet per table, its columns named by its `CREATE TABLE`, its first 500 rows, read page by page in the service from SQLite's documented file format (no SQLite linked); a `.db` that is not SQLite is refused | — |
| mdb accdb | a sheet per table somebody made, by the catalogue, its first 500 rows, read page by page in the service from the file (`scour_extract::access`; no engine linked); one locked with a password is refused | — |
| ttf otf ttc otc | its family, style and glyphs, and its letters — Turkish ones among them — drawn at five sizes as a picture | — |
| svgz · tga tpic qoi dds hdr rgbe xyze exr pbm pgm ppm pnm pam ff rle · jp2 j2k j2c jpc jpf jpx · jxl · cur ani dib icns xbm xpm | the picture, decoded once for both faces (`scour_preview::picture`): the window shows the pixels, the bridge sends a PNG; `svgz` by resvg, HDR and OpenEXR tone-mapped, JPEG 2000 by `hayro-jpeg2000`, JPEG XL by `jxl-oxide`; an `.hdr`, `.dds`, `.ff` or `.rle` whose first bytes do not say so stays text | — |
| a camera's raw file: 3fr arw cr2 cr3 crw dcr dng erf iiq k25 kdc mef mos mrw nef nrw orf pef raf rw2 rwl sr2 srf srw x3f | the JPEG the camera wrote beside the sensor's data, the largest it holds, read from its part of the file | — |
| kra ora · sketch pages numbers key kth template nmbtemplate · xmind · cdr · procreate · odg otg odc odf odi oti sxd std · fcstd · vsdx vsdm vstx vstm · cbz · blend blend1 · eps epsf epsi · indd indt · afdesign afphoto afpub af · dwg dwt | the picture the program keeps of its document: a zip's merged image, cover or thumbnail (raster or Visio's metafile), Blender's, an EPS file's TIFF preview, InDesign's from its XMP, the largest PNG an Affinity file holds; a `.key`, `.std` or `.template` that is text stays text | — |
| stl obj ply off 3mf gltf glb 3ds | the model drawn from above and to one side, flat-shaded, its edges inked, its faces' colours kept; a cloud of points drawn as points; its size in the file's unit, surface, whether it is closed and then its volume, and what the file says of itself (`scour-mesh`: STL in binary or text, Wavefront OBJ, PLY in text or binary, OFF, 3MF with its components and the parts they point at, glTF 2.0 and GLB placed by their nodes, 3D Studio). An `.obj` or `.off` that is not text is not one; a glTF's buffers in files beside it are named, not read | — |
| plist webloc mobileconfig | an Apple property list, binary (`bplist00`) or XML, as a sheet of keys indented by depth, each with its kind and value; a signed profile's XML found inside it | — |
| crt cer der pem p7b p7c p7s csr crl · p12 pfx | a certificate as a card — subject, issuer, validity and days left, names, key, usages, fingerprints — a bundle or chain listed then drawn (twelve at most), a request, a revocation list; a key store's open parts read and its sealed ones counted with how they are sealed; a private key described, never shown (`scour-doctext`'s own DER reader, SHA-1 and SHA-256 written out) | — |
| lnk · torrent | a Windows shortcut's target, arguments, folder, icon, volume and times; a torrent's name, info hash (v1 and v2) and magnet link, trackers, web seeds and files | — |
| mid midi kar rmi | a piano roll drawn — channels coloured, drums apart, bars and octaves ruled — with its length, tempo, metre, key, instruments by their General MIDI names, tracks and a karaoke file's words | — |
| gpx tcx kml kmz geojson shp | the tracks, routes, areas and places drawn on a plain grid scaled to the latitude (no map tiles), measured — length, climb, time taken, speed — with tables of lines, places and a GeoJSON's properties; GPX, TCX, KML and GeoJSON only when they are text | — |
| ics ical · vcf vcard | a calendar's events, to-dos and journals as cards (twelve at most, else a table), their repeat rules in words; a contact's card with its photo, numbers, addresses and the rest; only when they are text | — |
| eyp | a letter between Turkish offices (e-Yazışma): its subject, number, date, sender, recipients, secrecy as the file writes it, what it answers and its attachments, then the letter's own words out of its PDF, then the files in the package. Its signatures are listed and not checked. Written from the format's names without a real one to read, so a name it does not know is passed over (`scour-doctext`'s `eyp`) | — |
| mobi azw azw3 prc | a Kindle book's cover, title, author and facts, then its text with its pictures; one locked to a reader, or packed with Huffman tables, shows its facts alone | — |
| npy npz · mbox | read in the service, whatever their size: an array's type, shape and first 1,999 rows and 79 columns as a grid (a table's fields as columns, the first slice of more dimensions), a bundle's arrays listed then each one's grid; a mailbox's messages one row each — date, sender, subject, size — counted up to 2 GB | — |
| img · qcow qcow2 · vmdk · vdi · vhd vhdx | a disk image read in the service through its own map, a few sectors at a time: the format, the disk's size and how much of it the file holds, its backing file or parent, snapshots, a VMware descriptor's files; then the partitions (GPT, MBR with its logical ones) each with its file system and label — ext2/3/4, Btrfs, XFS, FAT, exFAT, NTFS, swap, LUKS, LVM and more. Compressed qcow2 clusters and VMDK grains inflated; an encrypted one's partitions are not read, and an `.img` that is no disk is refused | — |
| heic heif hif heics heifs avif | decoded in pure Rust (`heifer` in `scour_preview::picture`: HEVC and AV1 still images at preview resolution so large grids stay bounded in memory, HEVC sequences' first frame; the page sends AVIF whole to the browser and the rest as PNG) | — |
| vsd vst vss pub max sldprt sldasm slddrw ipt iam idw ipn | the picture of itself a compound file keeps (`scour_extract::compound`, an OLE2 reader of our own; `scour_preview::picture`'s `embedded`): Inventor's PNG, or the metafile or bitmap among its properties. One that keeps none is looked into, below | — |
| xcf · dcm dicom · pcx · sgi rgba bw · ras sun | read by `scour_preview::picture` itself: GIMP's layers laid over each other by their places, strengths, masks, folders and the common ways of blending, made small first (`xcf`); a hospital's picture, its first frame by the window the machine set — plain, in runs, JPEG or JPEG 2000, no other packing, nothing of the patient (`dicom`); PC Paintbrush's, Silicon Graphics' and Sun's rows (`raster`) | — |
| psd psb | the flattened picture Photoshop keeps beside the layers (`scour-psd` via `scour_preview::picture`: read as it is scaled, a box of pixels sampled into each one shown, so a 285 MB file is 0.2 s; its transparency where the layers say the first alpha channel is it); ZIP-compressed or multichannel, the JPEG thumbnail among its resources | — |
| RTF | its pages where a converter is; else drawn by Scour (bold, italics, underlining, tables, in its code page) or its text | as Word's |
| udf | its text, UYAP's `content.xml` read in process; its pages where a plugin makes them — `scour-udf-pages`, Scour's own, lays them out as SVG in about a tenth of a second | a plugin (below) |
| anything else whose first 8 KB has no NUL | text: UTF-8; UTF-16 with its mark; else, with almost no control bytes, Windows-1254 as content search reads it | — |
| a program, a library or a part of one, whatever its name | drawn by Scour from what its first bytes say it is, never run: a Windows program's or library's picture, name, version, maker, machine, signature (that there is one, not whether it is good) and libraries; a Linux one's name, loader, libraries and what a kernel module says of itself; a Mac one's machines, system, signature and libraries; a static library's parts; a WebAssembly module's imports and exports; a Java class as its declaration; a compiled Python file's Python; an Android app's code by package (`scour-doctext`'s `program`) | a desktop's own thumbnail first, when it has one |
| a document, a database or an archive under another name or none | as what its first bytes say it is: SQLite, Access, RAR, 7z, tar, a package or a disk image by the service (`listing_by_bytes`), a font, a property list, a certificate, a shortcut, a torrent, MIDI, glTF, CHM or MOBI by the extractor (`scour_doctext`'s `known`) | as a program's |
| a file packed on its own (gzip, xz, Zstandard, bzip2, lzip) | what packed it, its name and size inside, and what is in it: its first 96 KB as text, or the file itself by this same table; 8 MiB unpacked at most | as a program's |
| a compound file (OLE2) | an Office document under another name as that document; a Visio drawing's words, unpacked; a Publisher publication's words and pictures; a Windows installer's product and its files, from its own tables; a Hangul document's paragraphs; any other, what its properties and its streams say (`scour-doctext`'s `compound`) | as a program's |
| woff woff2 | the plain font it was made from, put together again (`woff`: zlib, or brotli and WOFF 2's own way of writing shapes), drawn as a font is | as a program's |
| a Mac's disk image · its installer, a XAR · an Electron program's ASAR · CPIO · SquashFS | what each says of itself, and the files in those that list them (`boxes`): a disk image's partitions and packing, not the file system in it | as a program's |
| a model's weights: safetensors, GGUF, ONNX | its layers by name, shape and kind, what goes in and out, its parameters counted (`weights`); no number of it is read | as a program's |
| Parquet · MATLAB · pcap pcapng | a table's columns and rows counted, from its end; a MATLAB 5 file's variables, and of a 7.3 one, which is HDF5, its first line; how many packets, when and by what program (`data`) | as a program's |
| a gettext catalogue (`.mo`) · a colour profile (`.icc`) | each text beside its translation; what device it is for, its colours and maker (`catalogue`, `profile`) | as a program's |
| a locked file: KeePass, Password Safe, LUKS, BitLocker, OpenSSL's, age's, a Mac's encrypted image | that it is locked, and by what (`sealed`) | as a program's |
| anything else | what can be seen in it: the PNG and JPEG pictures in its bytes, its runs of text, its first 256 bytes (`scour-doctext`'s `raw`); of a file past 16 MiB, its first and last 8 are looked at. An empty one, its facts | as a program's |

**A file nothing shows is looked into.** The service says so (`Look::seen`)
when a file's name and first bytes give a face nothing to draw; the face then
asks for its flow as it does a document's (`Request::Flow`), once the desktop
has no thumbnail of it. The extractor tells what it is by its bytes
(`scour_doctext::seen`): no extension is asked, so a program renamed is still
one. A `.binary()` row whose reader refuses the file ends here too.

**Scour's words in a flow** — a fact's label, a heading, "not signed" — are
msgids carried beside their English (`scour_flow::Said`), and the face puts
them in its reader's language (`Flow::say`); what the file itself says is
never touched. A test holds every one of them to the shipped catalogue.

**What is packed opens as folders.** A zip by its first bytes, whatever its
name — a document, a book, an application's package — and every archive the
table lists (zip, tar, RAR, 7z, deb, rpm, cab, iso) put a button in the
preview's head (`Look::opens`, set by the service). It asks for every entry,
up to 20,000 rather than the sheet's 2,000 (`Request::Flow` with `archive`,
`scour_extract::entries_of`), and draws them with the rail's folder tree's
lines (`scour_ui::archive`): folders made from the paths under them, folders
first, one folder alone at the top open. The window's is `archive_view.rs`,
the page's `131-archive.js`, held to the crate by a test.

**Plugins make pages** (`scour_preview::plugins`). A TOML file in the config
folder's `plugins` (`~/.config/scour/plugins`, `%APPDATA%\scour\config\plugins`)
names extensions and a command that writes `{in}` as pages to `{out}`: a
PDF, or with `output = "svg"` a folder of `1.svg`, `2.svg`, … that needs no
PDF renderer; `{dir}` is that folder, where a program named bare is looked
for first. The plugins naming an extension are tried in their files' name
order until one makes pages, before the Office converter. The face runs it,
as the person — the window, the page's bridge, each keeping what it made with
the Office PDFs and never trying a failed one twice — and shows the pages as
a PDF's, the words the service read standing until they come; the page has
SVG pages from the bridge as PNGs, drawn as the window draws them. A plugin
is its own program, never linked into a face: `plugins/udf-pages`
(`scour-udf-pages`) is Scour's for UYAP's `.udf` — paragraphs, fonts,
alignment, lists, tables, pictures, header, footer, page numbers — laid out
leniently, never refusing; a page exactly as the editor prints it is
Colpan's. **The
service never reads that folder**: it may run as root or SYSTEM. Settings'
"Previews on this machine" names each plugin, and each file that is not one
with why.

**Copying from the preview, in the window.** Its text is a field that cannot
be typed into: a drag selects, Ctrl+C and Ctrl+A work, Caps Lock or not. A
drawing's paragraphs and cells are Slint's selectable styled text, a
selection one paragraph or cell at a time (a press takes the focus from the
last). A right press over the preview opens its menu — Copy, Select all, Copy
all, and for a drawing Show as text — taken in the window's own event filter
(`frame::on_right_press`), because a drawing's text takes every press for
itself. "Copy all" copies a drawing as `Flow::plain_text` writes it. In the
list, Ctrl+A with the query already all selected, or empty, selects every row
in hand, as the page's list does.

Space opens the desktop's own preview where there is one: `qlmanage`,
`sushi`, `gnome-sushi`, `nemo-preview`, `gloobus-preview`, `QuickLook.exe`, or
`scour-web --quicklook CMD`. The settings show, under the list's section, what
this machine has (`scour_preview::means`).

Pictures are **thumbnail first**: a 380-pixel panel does not decode forty
megapixels. Failing that, the service is asked (the same door as the grid, the
same four-at-a-time limit); a file under 512 KB is drawn directly — icons,
screenshots and the thumbnail cache's own files fall in that class.

**Two Slint traps, both found by measuring.** Binding a child's
`preferred-height` to its parent's `height` is a cycle, and Slint's answer is
to draw nothing. And a list whose own minimum is wider than the window squeezes
its sibling to fifty pixels: `min-width: 0px` on the list means "may be cut on
the right", and it is the only way the panel can take its width.

---

## 11. Where the next features go

| feature | where | joins at |
|---|---|---|
| index of contents | a crate of its own, implementing a trait in `scour-core` | `holding()` in `scour-engine/src/content.rs`, named in `scourd/src/wire.rs` |
| a new document format | `scour-extract` | its container and text layers; grep and the preview both read it from there |
| richer preview | `scour-preview`, reading document text through `scour-extract`; what only a face can do, `scour-show` | `Request::Preview`, new fields `#[serde(default)]` |
| AI-written queries | a crate depending on `scour-query` only: a sentence in, a query and its reading out | a request the service answers, so every face has it and one place holds the key and the consent |
| a plugin | a process of its own, linking `scour-client` | the socket, as `scour-mcp` does |

The tables a plugin would add rows to are already tables: extractors
(`scour-extract`), actions (`scour_ui::menu`), query fields
(`scour-query/src/fields.rs`). A loader comes when there is a second author.
