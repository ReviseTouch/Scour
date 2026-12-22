//! The language, written down.
//!
//! Served verbatim by the `scour_syntax` MCP tool and printed by `scour syntax`.
//! It lives next to the parser, and the smoke tests check that every example in
//! it parses to what it claims.

/// Reference for the Scour query language.
pub const SYNTAX: &str = r#"# Scour query syntax

A query is a list of terms separated by spaces. Every term must match.

## Structure

| Syntax | Meaning |
|---|---|
| `a b` | both must match (AND) |
| `a|b` | either may match (OR) |
| `a;b` | both must match (AND), like a space; inside `ext:` and `kind:` it lists alternatives |
| `!a` | must not match (NOT) |
| `"two words"` | exact phrase; wildcards inside are literal characters |
| `*` | any run of characters |
| `?` | exactly one character |
| `(a | b) c` | the same as `a|b c`, written with room to breathe |

Parentheses group **only when there is a `|` inside them**. A parenthesis is an
ordinary character in a filename and a common one — `rapor (1).pdf` — so
anywhere else they are text. Nesting is not supported: a query is groups
AND-ed together and a group is alternatives OR-ed, which is one level by
construction. `(a|b) (c|d)` works; `(a (b|c))` would need a tree. An empty
`()`, like an empty `""`, asks for nothing.

A bare word matches any part of the file name. A pattern containing `*` or `?`
matches the name **end to end**: `*.rs` matches `main.rs` but not `main.rst`.

**A word with a `/` in it is about the path**, not the name — no name holds a
separator, so `Projeler/Scour` could otherwise match nothing at all. It is the
same as writing `path:Projeler/Scour`, and it costs what that costs: nothing
indexes paths, so a path term is a scan of them.

## Fields

| Syntax | Meaning |
|---|---|
| `ext:rs` | extension is `rs` |
| `ext:rs;toml;md` | extension is any of these |
| `ext:rs ; toml` | the same — spaces around a `;` inside a field's value are closed up |
| `path:src/api` | the full path contains this |
| `under:/home/u/Projeler` | anywhere below this folder |
| `parent:/home/u` | directly inside this folder, one level down |
| `file:` | files only |
| `folder:` | folders only |
| `size:>1mb` | larger than a megabyte |
| `kind:code` | one of: folder, code, doc, image, data, config, archive, package, exec, audio, video, font, build, file (also `extractable` for archive + package) |
| `dm:7d` | modified in the last 7 days |
| `dc:2026-01-31` | created on that day |
| `da:>2026-01-01` | accessed after that day |
| `content:invoice` | the file's contents hold this text; the files the rest of the query names are read, so narrow it |
| `content:~invoice` | the contents hold this word or one a letter off, as `fuzzy:` forgives it; `content:\~x` is a tilde |
| `zip:` | walk and search entries inside real `.zip` archives (`inzip:` alias; `withzip:` for disk + `.zip` together) |
| `mine:` | your own files: not the system's, nor what programs and their tools keep for themselves; `!mine:` is all the others |
| `all:` | the whole system for this query, when searches are set to your own files |

## What the filesystem knows

The columns an index has always held and no query could name. This is what
`find` gets reached for, and it answers from the index instead of from a walk.

| Syntax | Meaning |
|---|---|
| `node:l` | what the filesystem made it: `f` file, `d` folder, `l` symlink, `s` socket, `p` fifo, `b` block, `c` char |
| `perm:644` | permissions are exactly these |
| `perm:-200` | has **all** of these bits |
| `perm:/222` | has **any** of these bits |
| `suid:` `sgid:` `sticky:` | the three special bits, by name |
| `ww:` | world-writable — `perm:/002`, spelled the way it is asked about |
| `user:root` `user:1000` | owned by this user, by name or number |
| `group:root` `group:0` | owned by this group |
| `depth:3` | the path has exactly three components; `depth:<=4`, `depth:>8` |
| `regex:^[0-9]{4}-` | the name matches this regular expression |
| `fuzzy:raporr` | the name contains this, give or take a typing mistake |
| `letters:scrgui` | the name has these letters in this order, with anything between: `scour-gui` |

`depth:` counts `/` from the root: `/home` is 1 and `/home/u/a.rs` is 3. A bare
number means **exactly** — unlike `size:`, where a bare number means "at
least", because nobody looks for a file of exactly one megabyte and everybody
means "three deep" by `depth:3`.

`regex:` is anchored nowhere, exactly as `grep -E` is: `^main` and `\.rs$` both
say what they look like. It runs against the folded name, so it is
case-insensitive like everything else — including Turkish dotted and dotless
i, which no `(?i)` flag gets right. **Nothing narrows it**: a pattern says
nothing a trigram index can read, so put a cheaper term beside it when the set
is large.

`fuzzy:` forgives a letter wrong, missing, extra, or two swapped: none in a
term of up to four characters, one up to ten, two beyond. Settings → Search
can offer it when a search finds nothing, or apply it to every word. `letters:`
is never applied for you, and **nothing narrows it**: every name is read.

`kind:` and `node:` are different questions and both are worth asking.
`kind:` is what a file **is** — a document, an image, code. `node:` is what
the filesystem **made** it, and it is the only one that can tell a symlink
from what it points at.

Names are resolved on the machine holding the index, from its own accounts —
`/etc/passwd` and `/etc/group`, or a Mac's directory service — because that is
where the answer to "who is `root`" lives.

**The permission bits are only as true as the filesystem.** A mount that
supplies them — NTFS, the FAT family — has them withheld at index time rather
than stored, so `perm:` and `suid:` find nothing on such a volume instead of
finding everything. `node:` is unaffected.

Inside `ext:` and `kind:`, `;` lists alternatives — `ext:rs;toml` is "extension
is rs or toml" and `kind:doc;image` is "type is document or image". Between
terms it separates them as a space does (`opus;sonnet` requires both), and a
trailing `;` is ignored. Inside quotes it is an ordinary character: `"a ; b"`
looks for that text.

## Coming from Everything

Its spellings work here, so a decade of muscle memory does not have to be
unlearned. Most are shorthand the language could already say, and `explain`
reads the expansion back — nothing happens that cannot be seen.

| Everything | means |
|---|---|
| `size:1mb..2mb` | `size:>=1mb size:<=2mb` — open at either end too: `size:1mb..` |
| `dm:2026-01-01..2026-02-01` | the same, for dates |
| `<a\|b> c` | grouping, as `(a\|b) c` |
| `pic:` `audio:` `video:` `doc:` `exe:` `archive:` `pkg:` | `kind:image`, `kind:audio`, … |
| `v:` `i:` `d:` `z:` `s:` `e:` | the same in two keystrokes: video, image, doc, archive, sound, exec. The window and the page write it out as the `kind:` capsule when it is left |
| `app:` `a:` | the applications, the system's own above the files and its program files among them; words after it, with or without a space (`app:krita`), narrow both |
| `empty:` | a file of no bytes |
| `startwith:IMG_` | `IMG_*` |
| `endwith:.pdf` | `*.pdf` |
| `len:>40` | the name is longer than forty characters |
| `case:README` | contains that, **spelled exactly so** |

`empty:` is files only, and deliberately: a folder's size is stored as zero and
its child count is not stored at all, so a folder rule would match every
folder. Saying less is better than that.

`!` before a shorthand negates the whole of it: `!size:1mb..2mb` is everything
outside that range, and `!empty:` every folder and every file with something in it.

Absent rather than approximated: `dupe:` and `child:` ask for a grouping this
index does not do, and the Windows `attrib:` letters name something a
filesystem here does not have.

## Sizes

Binary units: `b`, `kb`, `mb`, `gb`, `tb`. Operators `>`, `>=`, `<`, `<=`, `=`.
Without an operator, `size:1mb` means "at least 1 MB".

## Dates

`dm:` modified, `dc:` created, `da:` accessed.

* Relative: `24h`, `7d`, `2w`, `6m`, `1y`, or `today`, `yesterday`, `week`,
  `month`, `year`. These mean "within the last N", counted back from now.
* Absolute: `YYYY-MM-DD` in UTC. Without an operator it means *on* that day;
  with one (`dm:>2026-01-01`) it means what it says, counting whole days:
  `dm:<=2026-01-31` includes the 31st, `dm:>2026-01-31` starts on February 1,
  and `dm:2026-01-01..2026-01-31` is all of January.

## Matching

Search is case-insensitive. Turkish `i`, `ı`, `I` and `İ` are treated as the
same letter, so `ISTANBUL`, `İstanbul` and `ıstanbul` all find each other.

**Accents are ignored unless you type one.** `sirket` finds `şirket`, `cafe`
finds `café`, `strasse` finds `Straße`, and full-width `ＡＢＣ` is `abc` — for
Latin, Greek and Cyrillic letters, Hebrew points and Arabic vowel signs. A term
typed *with* a mark means it: `şirket` finds only `şirket`. Settings → Search
turns the ignoring off, and then every letter is only itself. `ext:` ignores
marks either way.

`under:` and `parent:` are the exception: they take a path and compare it the
way the filesystem stores it; a leading `~` is your home directory. They are
also much faster than `path:`, because the index holds every ancestor folder
as a term — prefer them for scoping.

Terms shorter than three characters cannot be answered by the index and are
rejected: it is built on trigrams.

## Notes for automated callers

* The parser never fails. An unrecognised field, or one whose value will not
  parse, is searched for as literal text — `size:abc` looks for the string
  "size:abc", and so does `boyut:1mb`, because there is no `boyut` field. If a
  query returns something unexpected, ask for its description to see how it was
  actually read.
* Field names are case-insensitive and folded like everything else, so `EXT:`,
  `Ext:` and `ext:` are one field, and `TÜR:` is `tür:`.
* `C:/Users` and `http://example` are not fields: a field name is two or more
  letters, of any alphabet, and nothing else. Both are read as path terms,
  having separators in them.
* Result counts are capped by default. A response marked `capped` means "at
  least this many", not "exactly this many".

## Examples

    rapor ext:pdf dm:30d          PDFs with "rapor" in the name, last 30 days
    *.log size:>100mb             log files over 100 MB
    folder: node_modules          folders named like node_modules
    path:src ext:rs !test         Rust files under src, excluding tests
    kind:image dm:today           images touched today
    under:/home/u/Projeler *.rs   Rust files anywhere in one project tree
    "annual report" ext:docx;pdf  an exact phrase, in two formats
"#;
