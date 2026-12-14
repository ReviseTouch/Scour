//! Off-thread selective archive extraction and virtual `.zip` member resolution.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use scour_extract::member::{
    DEFAULT_PREVIEW_MAX, MAX_OPEN_BYTES, ScopedMember, clear_staged_members,
    purge_legacy_member_dirs, scoped_member, stage_single_member,
};
use scour_i18n::Catalogue;
use slint::{ComponentHandle, SharedString};

use crate::ui::MainWindow;
use crate::{grouped, t};

static PREVIEW_LIMIT_BYTES: AtomicU64 = AtomicU64::new(DEFAULT_PREVIEW_MAX);

struct ActiveJob {
    id: u64,
    stop: Arc<AtomicBool>,
}

fn slot() -> &'static Mutex<Option<ActiveJob>> {
    static JOB: OnceLock<Mutex<Option<ActiveJob>>> = OnceLock::new();
    JOB.get_or_init(|| Mutex::new(None))
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn set_preview_limit_mb(mb: u32) {
    let bytes = match mb {
        0 => DEFAULT_PREVIEW_MAX,
        n => u64::from(n) << 20,
    };
    PREVIEW_LIMIT_BYTES.store(bytes, Ordering::Relaxed);
}

pub(crate) fn preview_limit_bytes() -> u64 {
    PREVIEW_LIMIT_BYTES.load(Ordering::Relaxed)
}

fn slot_tag(base: &str) -> String {
    format!("{base}-{}", std::process::id())
}

fn is_active(id: u64) -> bool {
    slot()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_some_and(|j| j.id == id)
}

pub(crate) fn init_cleanup() {
    purge_legacy_member_dirs(&[]);
    clear_all_staged();
}

pub(crate) fn clear_preview_slots() {
    clear_staged_members(None, Some(&slot_tag("peek")));
    clear_staged_members(None, Some(&slot_tag("media")));
}

pub(crate) fn clear_all_staged() {
    clear_preview_slots();
    clear_staged_members(None, Some(&slot_tag("open")));
}

/// Ephemeral file path for preview decoding; unlinks automatically when dropped.
pub(crate) fn scoped_preview_path(path: &str) -> Option<(PathBuf, Option<ScopedMember>)> {
    if let Some((archive, member)) = scour_core::path::split_archive_member(path) {
        let arch = scour_core::path::to_path(archive);
        let guard = scoped_member(&arch, member, preview_limit_bytes(), None).ok()?;
        let p = guard.path().to_path_buf();
        return Some((p, Some(guard)));
    }
    Some((scour_core::path::to_path(path), None))
}

/// Single-slot rolling runtime path for active paged doc or streaming media preview.
pub(crate) fn staged_preview_path(path: &str, tag: &str) -> Option<PathBuf> {
    if let Some((archive, member)) = scour_core::path::split_archive_member(path) {
        let arch = scour_core::path::to_path(archive);
        return stage_single_member(&arch, member, preview_limit_bytes(), None, &slot_tag(tag))
            .ok();
    }
    Some(scour_core::path::to_path(path))
}

/// Single-slot rolling runtime path when explicitly opening a member in an external app.
pub(crate) fn staged_open_path(path: &str) -> PathBuf {
    if let Some((archive, member)) = scour_core::path::split_archive_member(path) {
        let arch = scour_core::path::to_path(archive);
        let limit = preview_limit_bytes().max(MAX_OPEN_BYTES);
        if let Ok(staged) =
            stage_single_member(&arch, member, limit, None, &slot_tag("open"))
        {
            return staged;
        }
    }
    scour_core::path::to_path(path)
}

/// Disk path of the file or, for a virtual `archive.zip!/member` hit, its outer `.zip`.
pub(crate) fn disk_container_path(path: &str) -> PathBuf {
    match scour_core::path::split_archive_member(path) {
        Some((archive, _)) => scour_core::path::to_path(archive),
        None => scour_core::path::to_path(path),
    }
}

/// Check off-thread whether `scour-archive` can unpack `archive_path`, updating the UI.
pub(crate) fn probe_extractable(w: &MainWindow, archive_path: &str) {
    w.set_archive_can_extract(false);
    let weak = w.as_weak();
    let owned = archive_path.to_owned();
    std::thread::spawn(move || {
        let native = scour_core::path::to_path(&owned);
        let ok = scour_archive::format_of(&native).ok().flatten().is_some();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            if crate::archive_view::showing(&owned) {
                w.set_archive_can_extract(ok);
            }
        });
    });
}

/// Stop any active extraction job.
pub(crate) fn stop() {
    if let Some(job) = slot().lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        job.stop.store(true, Ordering::Release);
    }
}

/// Reset extraction bar properties when closing or switching archives.
pub(crate) fn reset_ui(w: &MainWindow) {
    stop();
    w.set_archive_extract_running(false);
    w.set_archive_extract_progress(0.0);
    w.set_archive_extract_status(SharedString::new());
    w.set_archive_extract_done_dir(SharedString::new());
}

/// Open the folder of the most recent completed extraction.
pub(crate) fn open_done_dir(w: &MainWindow) {
    let dir = w.get_archive_extract_done_dir().to_string();
    if !dir.is_empty() {
        let _ = scour_openers::open(Path::new(&dir).as_os_str());
    }
}

struct Labels {
    progress_tpl: String,
    done_tpl: String,
    stopped: String,
    failed_tpl: String,
}

/// Pick a destination folder and unpack `targets` (empty = all entries) with live progress.
pub(crate) fn start(w: &MainWindow, cat: &Catalogue, archive_path: String, targets: Vec<String>) {
    if archive_path.is_empty() || w.get_archive_extract_running() {
        return;
    }
    let stop_flag = Arc::new(AtomicBool::new(false));
    let job_id = next_id();
    {
        let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_some() {
            return;
        }
        *guard = Some(ActiveJob {
            id: job_id,
            stop: Arc::clone(&stop_flag),
        });
    }

    let labels = Labels {
        progress_tpl: t(cat, "Extracting {done}/{total}…").to_string(),
        done_tpl: t(cat, "Extracted {n} files").to_string(),
        stopped: t(cat, "Extraction stopped").to_string(),
        failed_tpl: t(cat, "Extraction failed: {why}").to_string(),
    };
    let weak = w.as_weak();

    std::thread::spawn(move || {
        let native_arch = scour_core::path::to_path(&archive_path);
        let default_dir = native_arch
            .parent()
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| scour_places::downloads().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));

        let Some(into) = rfd::FileDialog::new()
            .set_directory(&default_dir)
            .pick_folder()
        else {
            clear_job(job_id);
            return;
        };

        let starting_msg = labels
            .progress_tpl
            .replace("{done}", "0")
            .replace("{total}", "…");
        let _ = slint::invoke_from_event_loop({
            let weak = weak.clone();
            move || {
                if let Some(w) = weak.upgrade() {
                    w.set_archive_extract_done_dir(SharedString::new());
                    w.set_archive_extract_progress(0.0);
                    w.set_archive_extract_status(starting_msg.into());
                    w.set_archive_extract_running(true);
                }
            }
        });

        let mut last_push = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let outcome =
            scour_archive::extract_selected(&native_arch, &into, &targets, &mut |prog| {
                if stop_flag.load(Ordering::Acquire) {
                    return false;
                }
                let now = Instant::now();
                let finished = prog.total_files > 0 && prog.done_files >= prog.total_files;
                if finished || now.duration_since(last_push) >= Duration::from_millis(35) {
                    last_push = now;
                    let ratio = if prog.total_bytes > 0 {
                        (prog.done_bytes as f32 / prog.total_bytes as f32).clamp(0.0, 1.0)
                    } else if prog.total_files > 0 {
                        (prog.done_files as f32 / prog.total_files as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let leaf = prog.current.rsplit('/').next().unwrap_or(prog.current);
                    let head = labels
                        .progress_tpl
                        .replace("{done}", &prog.done_files.to_string())
                        .replace("{total}", &prog.total_files.max(1).to_string());
                    let msg = if leaf.is_empty() {
                        head
                    } else {
                        format!("{head} · {leaf}")
                    };
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if !is_active(job_id) {
                            return;
                        }
                        if let Some(w) = weak.upgrade()
                            && w.get_archive_extract_running()
                        {
                            w.set_archive_extract_progress(ratio);
                            w.set_archive_extract_status(msg.into());
                        }
                    });
                }
                true
            });

        let was_active = take_if_active(job_id);
        let into_str = into.to_string_lossy().into_owned();
        let _ = slint::invoke_from_event_loop(move || {
            if !was_active {
                return;
            }
            let Some(w) = weak.upgrade() else { return };
            w.set_archive_extract_running(false);
            match outcome {
                Ok(done) => {
                    w.set_archive_extract_progress(1.0);
                    w.set_archive_extract_status(
                        labels
                            .done_tpl
                            .replace("{n}", &grouped(done.files.max(1)))
                            .into(),
                    );
                    w.set_archive_extract_done_dir(into_str.into());
                }
                Err(scour_archive::Error::Stopped) => {
                    w.set_archive_extract_progress(0.0);
                    w.set_archive_extract_status(labels.stopped.into());
                    w.set_archive_extract_done_dir(SharedString::new());
                }
                Err(err) => {
                    w.set_archive_extract_progress(0.0);
                    w.set_archive_extract_status(
                        labels.failed_tpl.replace("{why}", &err.to_string()).into(),
                    );
                    w.set_archive_extract_done_dir(SharedString::new());
                }
            }
        });
    });
}

fn clear_job(id: u64) {
    let _ = take_if_active(id);
}

fn take_if_active(id: u64) -> bool {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|j| j.id == id) {
        *guard = None;
        return true;
    }
    false
}
