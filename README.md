# Scour

<img src="assets/scour.svg" width="72" alt="">

*Türkçe: [README.tr.md](README.tr.md)*

Scour is a file indexer and search tool for Linux. It keeps every file and
folder of the configured volumes in an index of its own, updates the index as
the filesystem changes, and answers searches from it in milliseconds. The same
index is exposed to language models through an MCP server. Scour is written in
Rust and depends on no external search engine or database.

**[revisetouch.com/scour](https://revisetouch.com/scour)** ·
**[Documentation](https://revisetouch.com/en/docs/scour/introduction)** ·
**[Releases](https://github.com/ReviseTouch/Scour/releases)**

> **Alpha release.** Scour is in daily use on one Linux machine, against an
> index of 4.8 million entries, and its measurements come from there. The
> Windows build runs on a few machines and the macOS build on one Mac; the
> tests pass on both. The index format may change between releases.

```
$ scour "ext:rs size:>10kb dm:7d"
      Code    5.18 MiB  /home/u/Projeler/Scour/target/release/build/scour-gui/out/main.rs
      Code    20.1 KiB  /home/u/Projeler/Scour/apps/scour/src/main.rs
      Code    30.2 KiB  /home/u/Projeler/Scour/apps/scour/src/render.rs
      Code    24.9 KiB  /home/u/Projeler/ColpanRust/crates/repo_latches/tests/surface_line_budget.rs
      Code    13.8 KiB  /home/u/Projeler/ColpanRust/crates/command_catalog/tests/panels.rs
5 of 1705 in 3.27 ms (28000 rows) · -n 40 for more
```

At a terminal the command prints five rows; when piped, forty. `-n` sets the
number.

## Interfaces

One service (`scourd`) holds the index; four interfaces connect to it over a
local socket and share its settings. The screenshots below were taken at the
same time with the same query, `kind:code dm:7d size:>10kb`, on an index of
4.7 million entries.

**Command line** — `scour`

![Scour on the command line](docs/img/command-line.webp)

**Window** — `scour-gui`, a native Slint application

![The Scour window](docs/img/window.webp)

**Browser** — `scour-web`, a local bridge that serves one page

![Scour in a browser](docs/img/browser.webp)

**Terminal** — `scour-tui`, a full-screen terminal interface

![Scour in a terminal](docs/img/terminal.webp)

## Performance

`find` walks the filesystem on every query. Scour walks it once, keeps an index
and follows changes. On the live index (4.8 million entries, 493 MiB on disk),
measured as complete round trips — socket, parse, search, sort, count and
forty rows:

| query | ms |
|---|---:|
| `rapor` | 7.9 |
| `size:>10mb` | 7.5 |
| `kind:code dm:7d` | 16.7 |
| `kind:image` (1.6 million matches) | 37.3 |

The index is memory-mapped: it lives in the page cache and the kernel can
reclaim it under pressure, so searching costs tens of megabytes of resident
memory rather than the size of the index. Change notifications are not
treated as complete: a watched source also receives a full reconciliation
pass once a day, when the machine is quiet and with one thread; one without a
watch every 30 minutes, and every minute if it has no write counter either.
The measurements and the commands that produced them are in
[docs/MEASUREMENTS.md](docs/MEASUREMENTS.md).

## Installation

### From a release

```bash
tar xzf scour-0.2.0-alpha.14-linux-x86_64.tar.gz
cd scour-0.2.0-alpha.14-linux-x86_64
./install.sh
```

The script does not require a password. It installs eight binaries into
`~/.local/bin`, a menu entry and the icon — scalable plus nine raster sizes,
for the panels that do not draw an SVG — into `~/.local/share`, and on GNOME
and KDE binds **Super+F** to Scour (`SCOUR_KEY=ctrl+alt+s` selects another
key, `SCOUR_KEY=none` skips the binding). At a terminal it then offers to start
Scour with your session as a systemd user unit and waits until the index
answers; `--yes` accepts, `--no-service` skips the offer, and a run without a
terminal never asks. Removing those files uninstalls it.

A face that finds no service running starts one. The window, the terminal
interface and the browser bridge look for `scourd` beside their own binary and
on `PATH`, start it detached with its output in `scourd.log` under the state
directory, and wait up to ten seconds for the socket. This needs no systemd.
`SCOUR_NO_AUTOSTART=1` turns it off; the command line never starts anything.

The release binaries are built in a Debian 11 container and ask for glibc 2.30
at most: Debian 11, Ubuntu 22.04, RHEL 9 and everything later. The window also
needs `libfontconfig1`, which every desktop has. The tarball was installed and
run in clean Ubuntu 22.04 and Fedora containers.

### Debian, Ubuntu and Fedora packages

```bash
sudo apt install ./scour-search_0.2.0.alpha.14-1_amd64.deb      # Debian 11 and later, Ubuntu 22.04 and later
sudo dnf install ./scour-search-0.2.0.alpha.14-1.x86_64.rpm     # Fedora
```

The package is `scour-search`, because Debian and Ubuntu already have a
`scour`: an SVG optimiser. Up to 0.2.0-alpha.12 this package was called
`scour` too, and apt took the optimiser for a newer version of it, so an
`apt upgrade` replaced Scour with the optimiser. Installing `scour-search`
replaces the old package, and brings Scour back where that happened. Both
have a `/usr/bin/scour`, so the optimiser and Scour cannot be installed
together.

Both carry the eight binaries, seven in `/usr/bin` and the privileged
`scour-watch` in `/usr/libexec/scour/`, the launchers, the menu entry, the
icon at four sizes and the user unit in `/usr/lib/systemd/user/`, which the
package enables for every account and starts in the sessions open while it
installs: the service runs with each session, as that account, whether a
window is open or not. An upgrade restarts it on the new binary, removing the
package stops it. `systemctl --user mask scourd.service` turns it off for one
account, a drop-in from `systemctl --user edit scourd.service` changes it for
one.
Watching changes as they happen is one more step, the only one that needs root
(see [Watching the filesystem](#watching-the-filesystem)):
`sudo /usr/libexec/scour/install-service`. `/usr/share/doc/scour-search/PACKAGE-NOTES`
says what a package puts where. The X11 and Wayland libraries the window loads
at run time are recommended, not required, so `--no-install-recommends` gives
the command line on a server. Installed and run in clean Debian 11, Debian 12,
Ubuntu 22.04, Ubuntu 24.04 and Fedora containers.
`scripts/package` builds both from compiled binaries; it needs `cargo-deb`,
`cargo-generate-rpm` and `rsvg-convert`.

### Flatpak

```bash
flatpak install --user flathub org.flatpak.Builder
flatpak run org.flatpak.Builder --user --install --force-clean \
    build-dir packaging/flatpak/com.revisetouch.Scour.yml
flatpak run com.revisetouch.Scour
```

The manifest is in `packaging/flatpak/`; Scour is not on Flathub yet. A
sandboxed Scour indexes and searches the whole filesystem, and the window,
the browser page and the terminal interface work, but it cannot place a
`fanotify` mark, so nothing is watched live: the service finds a change when
the volume's write counter moves and on its periodic reconciliation pass.
Thumbnails need a program the runtime does not ship. The socket lives inside
the sandbox, so the command line and the MCP server are reached as
`flatpak run --command=scour com.revisetouch.Scour` and
`flatpak run --command=scour-mcp com.revisetouch.Scour`. Settings and index
live under `~/.var/app/com.revisetouch.Scour/`, apart from a tarball install.
`packaging/flatpak/README.md` has the rest.

**Windows.** The release includes a zip; `install.cmd` in it installs for
the account, with no administrator: the files to `%LOCALAPPDATA%\Programs\Scour`,
a Start menu entry, and that folder on PATH. The window asks once whether to
start Scour with Windows. Every fixed drive is indexed by default, and without
an administrator each is walked folder by folder the first time. Settings has a
switch that runs Scour as a Windows service instead: it asks for an
administrator once, and from then on an NTFS drive is read from its file table
in seconds and followed through its change journal. It has been run on a few
Windows machines; FAT32 volumes have not been tried.

**macOS.** There is no release package yet. Build from source (below), then
`packaging/macos/make-app.sh` puts `Scour.app` in `~/Applications`; the command
line tools are inside it, in `Scour.app/Contents/MacOS`. It has been run on one
Apple silicon Mac. The home folder is indexed by default; the Mac's own disk
and any other can be switched on in Settings, and a disk plugged in is asked
about. macOS asks once each for Desktop, Documents, Downloads and the photo
library; the rest is indexed meanwhile, and each of those once it is answered.
A build signed ad hoc is a new program to macOS, so it asks again after every
rebuild; `make-app.sh --help` has two ways to be asked once. The key (⌃⌥F) is
held by the window, which stays running once opened: closing it takes it off
the screen and out of the Dock, and the key brings it back at once. The window
offers once to start Scour at login, out of sight and kept running from then
on, so the key works from the moment you log in; Settings has the switch. The
window's keys are a Mac's: ⌘ where Linux and Windows have Ctrl, the Mac's signs
on screen, and other keys where macOS keeps one for itself (⌘Space, ⌘H, ⌘Tab,
F11) or a Mac does it another way (⌥← word by word, ⌘↑ the folder above, ⌘⌫ to
the trash); F1 lists them, and the menu bar shows them beside what they do.

`scripts/check` runs the tests here and checks that the other two compile.

### From source

Requirements: Rust 1.95 or later ([rustup](https://rustup.rs)), `pkg-config`,
and the fontconfig development headers, which only the window needs:

| distribution | packages |
|---|---|
| Ubuntu, Debian | `sudo apt install pkg-config libfontconfig1-dev` |
| Fedora | `sudo dnf install pkgconf fontconfig-devel` |
| Arch | `sudo pacman -S pkgconf fontconfig` |

```bash
git clone https://github.com/ReviseTouch/Scour.git
cd Scour
cargo build --release
scripts/release                      # assembles dist/scour-<version>-linux-x86_64.tar.gz
cd dist && tar xzf scour-*-linux-x86_64.tar.gz && cd scour-*-linux-x86_64 && ./install.sh
```

A clean build takes a few minutes. If a C compiler is present it is used to
pin two libm symbols so the window also runs on older glibc versions; without
one the build still completes. To install by hand instead of `install.sh`:
`install -m755 target/release/scour{,d,-gui,-tui,-web,-watch,-mcp,-extractor} ~/.local/bin/`
(no menu entry and no shortcut in that case).

A binary's glibc floor is set by the machine that built it, so a tarball built
on a rolling distribution does not start on Ubuntu 22.04. `scripts/release-build`
builds the same eight binaries in a Debian 11 container (podman or docker) into
`target/container/release` and prints the floor each one asks for;
`scripts/release --container` packs those.

### Keyboard shortcut

Any combination can open Scour, and it is set from inside Scour: the window
and the browser page each have a "Keyboard shortcut" row, and at a terminal
`scour hotkey set super+f` does the same (`scour hotkey` shows the state,
`scour hotkey clear` removes it). Combinations are typed in one spelling:
`super+f`, `ctrl+alt+s`, `super+F2`. On GNOME, Cinnamon, MATE, XFCE, COSMIC,
Sway, i3 and Hyprland (configured by `hyprland.conf`) the key works at once, on
KDE after the next login; on Windows and a Mac Scour holds it itself. On other
desktops, and inside a Flatpak, Scour cannot write the binding: it shows the
command to bind by hand in the desktop's own keyboard settings, `scour-open` or
`flatpak run com.revisetouch.Scour`. The
installer offers Super+F (`SCOUR_KEY=ctrl+alt+s` picks another,
`SCOUR_KEY=none` skips it), and the window's first run offers it once. The key
runs the launcher, so it opens whichever face you last switched to; pressed
again while Scour is open, it brings the open window forward instead of
starting a second one.

Under GNOME on Wayland only the shell may bring a window forward, so Scour
ships a small Shell extension (`platform/gnome`) that does that one thing. The
installer and the packages put it in place, and setting the key turns it on;
GNOME loads a newly installed extension at the next login. Without it, or on
another desktop, a second press still opens Scour; the window may be flagged
in the taskbar instead of coming to the front.

### Watching the filesystem

On Linux, Scour watches with one `fanotify` mark per volume. The cost does not
depend on the number of directories. Placing a mark requires `CAP_SYS_ADMIN`;
`scourd` does not hold that capability. A separate helper, `scour-watch`,
places the marks, passes the descriptor on, drops the privilege and executes
`scourd`.

inotify is not used and there is no inotify fallback. inotify requires one
watch per directory from a budget shared by every program in the session;
exhausting it makes unrelated programs fail. Without a mark, `scourd`
reconciles a volume by walking it when the volume's write counter changes;
no change is lost, but changes appear later. Network and FUSE mounts have no
write counter and require the mark.

```bash
sudo bash packaging/install-service.sh [--user NAME] [ROOT...]   # from the tarball or a checkout
sudo /usr/libexec/scour/install-service [--user NAME] [ROOT...]  # from a package
systemctl start scour@<user>.service
```

The system unit is a template with one instance per account.
`scour@hasan.service` marks the filesystems named in `/etc/scour/hasan.conf`
(the roots given to the installer, default `/home`), drops to that account and
runs `scourd` as it, so an instance can only index what its account can read,
and its socket is in that account's own runtime directory. The account
defaults to the user who ran `sudo`. The installer places the helper under
root-owned `/usr/local/libexec/scour` (a package's is already root-owned in
`/usr/libexec/scour`), installs the template, and installs a polkit rule that
lets each account start, stop and restart its own instance without
authentication and nothing else. Run it again with `--user` to add
another person; an older single-user `scour.service` is migrated. Read both
files before installing. If the per-user unit is enabled for that account the
installer refuses until it is off: `systemctl --user disable --now
scourd.service`.

A mark covers a whole filesystem. On a machine several people share, an
instance is therefore told the names — not the paths, not the contents — of
files created, changed or removed anywhere on a marked filesystem, including
in folders its account cannot read. It drops every event it cannot place
under a folder it walked, but those names pass through its memory. On a
machine with one person that is nothing; on a shared one, weigh it first.

### Settings

Settings are in `~/.config/scour/config.toml`; `scour where` prints where
everything lives. With no file, Scour indexes your home directory. Each
`[[source]]` is a set of folders indexed together, and listing any replaces
that default, so name the home too:

```toml
[[source]]
name = "home"
roots = ["/home/you"]

[[source]]
name = "data"
roots = ["/mnt/data", "/srv/media"]
```

To read an edited file the service has to start again. Started by a face,
`scour stop` and then any face does it; under systemd, restart the unit
instead — `systemctl --user restart scourd`, or `systemctl restart
scour@<you>.service` for the system unit, since a service a face starts has
no mark to watch with. The system unit marks the filesystems named in
`/etc/scour/<you>.conf` and no others: a source on another disk is walked
when that disk's write counter moves until the installer is run again with
its root. The exclusion lists determine what is left out of the index;
consult them when an expected file is missing.

## Query language

Whitespace is AND, `|` is OR, `!` is NOT, quotes enclose a phrase, `*` and `?`
are wildcards, and `field:value` restricts a field.

```
rapor ext:pdf dm:30d          PDFs with "rapor" in the name, modified in the last 30 days
*.log size:>100mb             log files over 100 MB
under:~/Projeler *.rs         Rust files anywhere under one directory; ~ is your home
path:src ext:rs !test         Rust files under src, excluding tests
kind:image dm:today           images modified today
```

### Your files, or the whole system

The index holds everything; a switch at the start of the strip under the search
field chooses what a search shows. **My files** leaves out the system's folders,
hidden files, programs' data and caches, the inside of applications and photo
libraries, and what builds and package managers make. The other half says how
many more there are, and where your own files hold nothing, Enter shows the
system's.

The key is Ctrl+M in the window (⇧⌘M on a Mac), Alt+M in the browser page and F9
at a terminal; `scour reach mine` and `scour reach all` do the same from the
command line. One choice serves every face, and it changes the view alone:
nothing is indexed again. In a query, `mine:` asks for your own files, `!mine:`
for all the others, and `all:` for everything, whichever way the switch stands.
A search inside a folder of the system's, `under:/etc`, shows what is there.

`scour syntax` prints the reference. Searching is case-insensitive, and the
Turkish letters `i`, `ı`, `I` and `İ` are treated as one. Parsing does not
fail: an unrecognised field is searched for as text, and `scour explain
"<query>"` shows how a query was read.

## Report

The report answers "where are the bytes" for a folder, and every face draws the
same picture from the same numbers: one bar for the scope's bytes by age with a
legend, one bar for where the bytes are, the heaviest folders and the rest, then
a row a folder with its share behind the name, its own age strip, size, share and
files; a ring for the kinds, six and the rest, whose legend opens the search with
`kind:`; and the largest files as bars. The window and the browser page draw them
in pixels, the terminal face in block cells, and at a terminal `scour du` and
`scour facets` draw the strip and the bars too, while into a pipe they print the
table they always did. The shares come from one crate, `scour-chart`, which
rounds so a legend adds up to a hundred; the page's JavaScript copy is checked
against it on every test run.

## Duplicates

The browser face's report tab lists files that share a size, largest saving
first: each group leads with what deleting all but one copy would free, and
the heading adds the groups up and says whether they were read and proved
identical or merely share a size. Nothing is deleted on a size match. One
copy in each group carries a keep mark, the newest by default; "Move the
other N to trash" is enabled only after "Confirm by reading" has proved that
group identical, asks once, and goes to the desktop's trash, never to an
unlink. Every path has the search list's own menu. Several names of one file
(hard links) are one file, not copies: a group lists it under one name.

## MCP server

`scour-mcp` is a Model Context Protocol server with twelve read-only tools.
Every answer is bounded and states when it was truncated: `scour_tree` lists a
directory of a million entries as quickly as one of ten and reports how many
entries were omitted; `scour_count` returns a count without a listing;
`scour_facets` summarises a set of files by kind, extension or directory;
`scour_sources` reports which paths are indexed and which folders a rule
leaves out; `scour_disk_usage` weighs what the index holds and names what it
does not, so a folder that is skipped is never reported as empty, and says
which disk that is and how much of it is free. Rescanning, maintenance and
shutdown exist in the protocol and are not exposed to the model.

`scour mcp-config` prints the configuration for a client and the file it
belongs in:

| client | command |
|---|---|
| Claude Desktop | `scour mcp-config` → `claude_desktop_config.json` |
| Claude Code | `scour mcp-config --for claude-code` → a `claude mcp add` command |
| Codex | `scour mcp-config --for codex` → `~/.codex/config.toml` |
| Cursor | `scour mcp-config --for cursor` → `~/.cursor/mcp.json` |
| Gemini CLI | `scour mcp-config --for gemini` → `~/.gemini/settings.json` |
| VS Code | `scour mcp-config --for vscode` → `.vscode/mcp.json` |

`scourd` must be running; the MCP server is a client of it like every other
interface.

## Architecture

Only `scour-core` — types and traits — is depended on by more than one layer.

```
   scour (CLI)   scour-mcp   scour-web   scour-gui   scour-tui
        └─────────────── scour-proto ───────────────┘
                              │
                          scour-ipc          local socket, NDJSON
                              │
                           scourd            the only place concrete types are named
                              │
                        scour-engine         Box<dyn Source>, Arc<dyn Index>
                              │
         ┌─────────────── scour-core ───────────────┐
         │               types + traits             │
  scour-index-native   scour-source-fs   scour-query   scour-config   scour-i18n
```

The engine receives a source and an index through traits and does not know
their concrete types; replacing the index implementation is a one-line change
in `scourd`. The index stores rows newest first, keeps displayed text outside
the sorted columns, and indexes every ancestor directory as a term, so
removing a subtree is a single operation. The test suite compares every query
shape against a brute-force reference implementation.

Details: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); the file-kind taxonomy:
[docs/TAXONOMY.md](docs/TAXONOMY.md).

## Privacy

Scour makes one network request, and you can turn it off: once a day the
service asks GitHub which releases exist, through the system's `curl`,
sending only the program's name and version, and says so when a newer one is
out; nothing is downloaded. Settings → About → "Look for new versions", or
`scour updates off`, stops it. Nothing else is sent anywhere. The service
listens on a socket in your runtime directory. The browser bridge listens on
127.0.0.1 only, answers nothing without a token made fresh each run, refuses
a request whose `Origin` or `Host` is not its own or, on Linux, that comes from
another account's process, and serves its page under a policy that runs no
script but the page's. Nothing is deleted without asking:
the menus move files to the desktop's trash, and "Delete permanently" asks
first. The MCP server's tools only read.

## Languages

English is the source language. Translations are gettext catalogues in
`lang/`, compiled into the binaries and keyed by the English text.
`SCOUR_LANG=tr scour status` selects a language for one run. Shipped: English,
Turkish.

## License

MIT or Apache-2.0, at your option.
