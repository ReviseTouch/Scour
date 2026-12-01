//! Preview plugins: a program the owner names that turns a kind of file into
//! pages — a PDF, shown as any PDF is, or a picture a page. One TOML file a
//! plugin, in [`dir`]:
//!
//! ```toml
//! name       = "UYAP UDF"                     # optional: else the file's name
//! extensions = ["udf"]
//! command    = ["udf-convert", "{in}", "{out}"]
//! output     = "pdf"                          # or "svg"; optional, "pdf"
//! timeout    = 20                             # seconds, optional, 1 to 120
//! [env]
//! COLPAN_PDF_ENGINE = "rust"
//! ```
//!
//! In `command` and `env`, `{in}` is the file, `{out}` what to write and
//! `{dir}` the folder the TOML file is in. With `output = "pdf"`, `{out}` is
//! the PDF; with `"svg"`, an empty folder to write the pages in, `1.svg`,
//! `2.svg`, … — drawn by Scour as they are, no PDF renderer needed, and the
//! quicker way when a program can lay out the pages itself (`pages`). A program named bare that lies in
//! that folder (`udf-convert`, `udf-convert.exe`) is run from there, else
//! from `PATH`. The plugins that name an extension are tried in their files'
//! name order until one makes a PDF — `10-fast.toml`, then `20-sure.toml` —
//! and come before the Office converter. A PDF made is kept with the Office
//! ones, by the file and the plugin's own text, so a changed plugin makes it
//! again.
//!
//! **Only a face runs one** — the window, the page's bridge: the person's own
//! programs, as that person. The service never asks here (it may run as root
//! or SYSTEM), so a file in someone's config folder runs nothing with more
//! rights than they have.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds a plugin is given when it says nothing, and the most it may ask.
const TIMEOUT: u64 = 20;
const TIMEOUT_MAX: u64 = 120;

/// What a plugin writes at `{out}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// One PDF.
    Pdf,
    /// A folder of pages, `1.svg` on.
    Svg,
}

/// One plugin, as read from its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    /// Lowercase, without the dot.
    pub extensions: Vec<String>,
    pub command: Vec<String>,
    pub output: Output,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    /// The TOML file it was read from.
    pub file: PathBuf,
    /// Its text hashed: what a made PDF is kept by, beside the file's own.
    stamp: u64,
}

/// What [`dir`] holds: the plugins read, and each file that is not one, why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loaded {
    pub plugins: Vec<Plugin>,
    pub problems: Vec<(PathBuf, String)>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: Option<String>,
    extensions: Vec<String>,
    command: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    timeout: Option<u64>,
    output: Option<String>,
}

/// `~/.config/scour/plugins`, or the platform's equivalent: beside
/// `config.toml` (`scour-config`).
pub fn dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "scour")
        .map(|d| d.config_dir().join("plugins"))
        .unwrap_or_else(|| PathBuf::from("plugins"))
}

/// Read one plugin from its file's text.
pub fn parse(file: &Path, text: &str) -> Result<Plugin, String> {
    let raw: Raw = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let output = match raw.output.as_deref() {
        None | Some("pdf") => Output::Pdf,
        Some("svg") => Output::Svg,
        Some(_) => return Err("output: \"pdf\" or \"svg\"".into()),
    };
    let extensions: Vec<String> = raw
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .collect();
    if extensions.is_empty()
        || extensions
            .iter()
            .any(|e| e.is_empty() || e.contains(['/', '\\', '.']))
    {
        return Err("extensions: one or more, each like \"udf\"".into());
    }
    if raw.command.first().is_none_or(|p| p.trim().is_empty()) {
        return Err("command: the program first, then its arguments".into());
    }
    if !raw.command[1..].iter().any(|a| a.contains("{out}")) {
        return Err("command: {out}, the PDF to write, is not in it".into());
    }
    let timeout = raw.timeout.unwrap_or(TIMEOUT);
    if !(1..=TIMEOUT_MAX).contains(&timeout) {
        return Err(format!("timeout: 1 to {TIMEOUT_MAX} seconds"));
    }
    let name = raw
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            file.file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
        });
    Ok(Plugin {
        name,
        extensions,
        command: raw.command,
        output,
        env: raw.env.into_iter().collect(),
        timeout: Duration::from_secs(timeout),
        file: file.to_path_buf(),
        stamp: fnv(text.as_bytes(), 0xcbf2_9ce4_8422_2325),
    })
}

/// Every `*.toml` in `dir`, by name.
pub fn load(dir: &Path) -> Loaded {
    let mut loaded = Loaded::default();
    for file in tomls(dir) {
        match std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|text| parse(&file, &text))
        {
            Ok(p) => loaded.plugins.push(p),
            Err(why) => loaded.problems.push((file, why)),
        }
    }
    loaded
}

fn tomls(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                && p.is_file()
        })
        .collect();
    files.sort();
    files
}

/// What [`dir`] holds now. Read again when a file in it is added, removed or
/// changed — a listing and a stat each, a preview's worth of nothing — so a
/// plugin dropped in works without the window being started again.
pub fn current() -> Arc<Loaded> {
    type Seen = (Vec<(PathBuf, Option<SystemTime>, u64)>, Arc<Loaded>);
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let dir = dir();
    let listing: Vec<(PathBuf, Option<SystemTime>, u64)> = tomls(&dir)
        .into_iter()
        .map(|p| {
            let m = std::fs::metadata(&p).ok();
            let when = m.as_ref().and_then(|m| m.modified().ok());
            let len = m.map_or(0, |m| m.len());
            (p, when, len)
        })
        .collect();
    let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((was, loaded)) = seen.as_ref()
        && *was == listing
    {
        return loaded.clone();
    }
    let loaded = Arc::new(load(&dir));
    *seen = Some((listing, loaded.clone()));
    loaded
}

/// The plugins that name `path`'s extension, in the order they are tried.
pub fn for_path(path: &Path) -> Vec<Plugin> {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Vec::new();
    };
    let ext = ext.to_lowercase();
    current()
        .plugins
        .iter()
        .filter(|p| p.extensions.contains(&ext))
        .cloned()
        .collect()
}

/// `path` made into pages by the first of its plugins that makes them: a
/// PDF, or a folder of SVG pages.
pub fn made(path: &Path) -> Option<PathBuf> {
    for_path(path).iter().find_map(|p| make(p, path))
}

impl Plugin {
    /// The command that makes `output` of `input`, not yet run.
    pub fn command_for(&self, input: &Path, output: &Path) -> Command {
        let folder = self.file.parent().unwrap_or(Path::new("."));
        let fill = |s: &str| -> OsString {
            match s {
                "{in}" => input.as_os_str().to_owned(),
                "{out}" => output.as_os_str().to_owned(),
                "{dir}" => folder.as_os_str().to_owned(),
                s => s
                    .replace("{in}", &input.to_string_lossy())
                    .replace("{out}", &output.to_string_lossy())
                    .replace("{dir}", &folder.to_string_lossy())
                    .into(),
            }
        };
        let mut cmd = Command::new(self.program(folder));
        cmd.args(self.command[1..].iter().map(|a| fill(a)));
        for (k, v) in &self.env {
            cmd.env(k, fill(v));
        }
        cmd
    }

    /// The program: beside the plugin's file when it is named bare and lies
    /// there, else as named, for the system to find on `PATH`.
    fn program(&self, folder: &Path) -> PathBuf {
        let named = &self.command[0];
        if !named.contains(['/', '\\']) {
            let beside = folder.join(named);
            let exe = folder.join(format!("{named}.exe"));
            for p in [beside, exe] {
                if p.is_file() && (cfg!(windows) || !p.extension().is_some_and(|e| e == "exe")) {
                    return p;
                }
            }
        }
        PathBuf::from(named)
    }
}

/// `path` made into pages by `plugin`, kept with the Office PDFs; None when
/// they could not be made. One made at a time, and one that failed is not
/// tried again while this program runs: a preview passes over a file often.
pub fn make(plugin: &Plugin, path: &Path) -> Option<PathBuf> {
    make_in(plugin, path, &crate::office::cache_root().join("doc-pdf"))
}

fn make_in(plugin: &Plugin, path: &Path, pdf_dir: &Path) -> Option<PathBuf> {
    static FAILED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = fnv(
        &plugin.stamp.to_le_bytes(),
        crate::office::key_of(path, meta.len(), mtime),
    );
    let failed = || FAILED.lock().unwrap_or_else(|p| p.into_inner());
    if failed().contains(&key) {
        return None;
    }
    std::fs::create_dir_all(pdf_dir).ok()?;
    let svg = plugin.output == Output::Svg;
    let target = pdf_dir.join(format!(
        "{key:016x}.{}",
        if svg { "svgpages" } else { "pdf" }
    ));
    let done = |t: &Path| if svg { t.is_dir() } else { t.is_file() };
    if done(&target) {
        return Some(target);
    }
    let _one = crate::office::CONVERT_LOCK
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if done(&target) {
        return Some(target);
    }
    // Written aside and moved when whole: a plugin killed at its timeout
    // leaves no half a document to be kept. Aside by process: the window and
    // the page's bridge may make the same one at once, each under its own lock.
    let part = pdf_dir.join(format!(
        "{key:016x}.{}.part.{}",
        std::process::id(),
        if svg { "svgpages" } else { "pdf" }
    ));
    let clear = |p: &Path| {
        let _ = std::fs::remove_file(p);
        let _ = std::fs::remove_dir_all(p);
    };
    clear(&part);
    if svg {
        std::fs::create_dir_all(&part).ok()?;
    }
    let ran = crate::office::run_quiet_bounded(plugin.command_for(path, &part), plugin.timeout);
    let whole = if svg {
        is_svg(&crate::pages::svg_page_path(&part, 1))
    } else {
        is_pdf(&part)
    };
    let made = ran && whole && std::fs::rename(&part, &target).is_ok();
    clear(&part);
    crate::office::prune_cache(pdf_dir);
    if !made {
        failed().insert(key);
        return None;
    }
    Some(target)
}

/// Its first bytes are an SVG's, or XML's, which one is.
fn is_svg(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 256];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..n]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || head.starts_with("<?xml")
}

fn is_pdf(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 5];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"%PDF-"
}

fn fnv(bytes: &[u8], seed: u64) -> u64 {
    bytes.iter().fold(seed, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
#[path = "plugins_tests.rs"]
mod tests;
