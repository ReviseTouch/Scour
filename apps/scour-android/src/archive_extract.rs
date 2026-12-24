//! Selective archive extraction, destination choices, and virtual `.zip` member
//! materialization on Android.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use scour_show::member::{
    DEFAULT_PREVIEW_MAX, MAX_OPEN_BYTES, clear_staged_members, purge_legacy_member_dirs,
    stage_single_member,
};
use slint::ComponentHandle;

use crate::text::Words;
use crate::ui::{Fact, Peek, Phone};
use crate::{found, model};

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
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn members_root() -> PathBuf {
    scour_device::cache().join("members")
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

pub(crate) fn init_cleanup() {
    let root = members_root();
    purge_legacy_member_dirs(&[&root]);
    clear_staged_members(Some(&root), None);
}

pub(crate) fn clear_preview_slots() {
    let root = members_root();
    clear_staged_members(Some(&root), Some("peek"));
}

/// Single-slot rolling cache path for active preview of a virtual `.zip` member.
pub(crate) fn staged_preview_path(path: &str) -> Option<PathBuf> {
    if let Some((archive, member)) = scour_core::path::split_archive_member(path) {
        let arch = Path::new(archive);
        let root = members_root();
        return stage_single_member(arch, member, preview_limit_bytes(), Some(&root), "peek").ok();
    }
    Some(PathBuf::from(path))
}

/// Single-slot rolling cache path when opening or sharing a virtual `.zip` member externally.
pub(crate) fn staged_open_path(path: &str) -> PathBuf {
    if let Some((archive, member)) = scour_core::path::split_archive_member(path) {
        let arch = Path::new(archive);
        let root = members_root();
        let limit = preview_limit_bytes().max(MAX_OPEN_BYTES);
        if let Ok(staged) = stage_single_member(arch, member, limit, Some(&root), "open") {
            return staged;
        }
    }
    PathBuf::from(path)
}

/// Disk path of the file itself, or of its outer `.zip` archive for a virtual member.
pub(crate) fn disk_container_path(path: &str) -> PathBuf {
    match scour_core::path::split_archive_member(path) {
        Some((archive, _)) => PathBuf::from(archive),
        None => PathBuf::from(path),
    }
}

pub(crate) fn can_extract(archive_path: &Path) -> bool {
    scour_archive::format_of(archive_path)
        .ok()
        .flatten()
        .is_some()
}

pub(crate) fn archive_stem(archive_path: &Path) -> String {
    let raw = archive_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extracted".into());
    match raw.strip_suffix(".tar") {
        Some(base) if !base.is_empty() => base.to_owned(),
        _ => raw,
    }
}

/// Destination options offered in the bottom sheet before extraction begins.
pub(crate) fn destinations(
    archive_path: &Path,
    volumes: &[scour_device::Volume],
    t: &Words,
) -> Vec<Fact> {
    let mut out = Vec::new();
    let parent = archive_path
        .parent()
        .filter(|p| p.is_dir())
        .map(Path::to_path_buf)
        .or_else(|| volumes.first().map(|v| v.path.join("Download")))
        .unwrap_or_else(scour_device::home);
    let stem = archive_stem(archive_path);
    let sub = parent.join(&stem);
    let sub_str = sub.to_string_lossy().into_owned();
    out.push(Fact {
        label: t.with("New folder {name}/", &[("name", &stem)]).into(),
        value: found::short(&sub_str, volumes, t).into(),
        link: sub_str.into(),
    });

    let parent_str = parent.to_string_lossy().into_owned();
    out.push(Fact {
        label: t.get("Archive's folder").into(),
        value: found::short(&parent_str, volumes, t).into(),
        link: parent_str.clone().into(),
    });

    if let Some(main) = volumes.iter().find(|v| !v.removable) {
        for name in ["Download", "Documents"] {
            let dir = main.path.join(name);
            let dir_str = dir.to_string_lossy().into_owned();
            if dir_str != parent_str && (name == "Download" || dir.is_dir()) {
                out.push(Fact {
                    label: name.into(),
                    value: found::short(&dir_str, volumes, t).into(),
                    link: dir_str.into(),
                });
            }
        }
    }

    out.push(Fact {
        label: t.get("Custom folder…").into(),
        value: found::short(&parent_str, volumes, t).into(),
        link: ":custom".into(),
    });
    out
}

pub(crate) fn stop() {
    if let Some(job) = slot().lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        job.stop.store(true, Ordering::Release);
    }
}

pub(crate) fn reset_ui(w: &Phone) {
    stop();
    let p = w.global::<Peek>();
    p.set_archive_dest_open(false);
    p.set_archive_dests(model(Vec::new()));
    p.set_archive_extracting(false);
    p.set_archive_progress(0.0);
    p.set_archive_status("".into());
    p.set_archive_done_dir("".into());
}

/// Unpack `targets` (empty = all entries) of `archive_path` into `into` off-thread.
pub(crate) fn start(
    w: &Phone,
    archive_path: PathBuf,
    into: PathBuf,
    targets: Vec<String>,
    language: String,
) {
    let p = w.global::<Peek>();
    if p.get_archive_extracting() {
        return;
    }
    let stop_flag = Arc::new(AtomicBool::new(false));
    let job_id = next_id();
    {
        let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        if let Some(prev) = guard.take() {
            prev.stop.store(true, Ordering::Release);
        }
        *guard = Some(ActiveJob {
            id: job_id,
            stop: Arc::clone(&stop_flag),
        });
    }

    let words = Words::new(&language);
    p.set_archive_dest_open(false);
    p.set_archive_done_dir("".into());
    p.set_archive_progress(0.0);
    p.set_archive_status(
        words
            .with(
                "Extracting {done}/{total}…",
                &[("done", "0"), ("total", "…")],
            )
            .into(),
    );
    p.set_archive_extracting(true);

    let weak = w.as_weak();
    std::thread::spawn(move || {
        let mut last_push = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let outcome =
            scour_archive::extract_selected(&archive_path, &into, &targets, &mut |prog| {
                if stop_flag.load(Ordering::Acquire) {
                    return false;
                }
                let now = Instant::now();
                let finished = prog.total_files > 0 && prog.done_files >= prog.total_files;
                if finished || now.duration_since(last_push) >= Duration::from_millis(40) {
                    last_push = now;
                    let ratio = if prog.total_bytes > 0 {
                        (prog.done_bytes as f32 / prog.total_bytes as f32).clamp(0.0, 1.0)
                    } else if prog.total_files > 0 {
                        (prog.done_files as f32 / prog.total_files as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let done_s = prog.done_files.to_string();
                    let total_s = prog.total_files.max(1).to_string();
                    let head = words.with(
                        "Extracting {done}/{total}…",
                        &[("done", &done_s), ("total", &total_s)],
                    );
                    let leaf = prog.current.rsplit('/').next().unwrap_or(prog.current);
                    let msg = if leaf.is_empty() {
                        head
                    } else {
                        format!("{head} · {leaf}")
                    };
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        let p = w.global::<Peek>();
                        if p.get_archive_extracting() {
                            p.set_archive_progress(ratio);
                            p.set_archive_status(msg.into());
                        }
                    });
                }
                true
            });

        clear_job(job_id);
        let into_str = into.to_string_lossy().into_owned();
        let _ = weak.upgrade_in_event_loop(move |w| {
            let p = w.global::<Peek>();
            p.set_archive_extracting(false);
            match outcome {
                Ok(done) => {
                    let count = words.grouped(done.files.max(1));
                    p.set_archive_progress(1.0);
                    p.set_archive_status(
                        words.with("Extracted {n} files", &[("n", &count)]).into(),
                    );
                    p.set_archive_done_dir(into_str.into());
                }
                Err(scour_archive::Error::Stopped) => {
                    p.set_archive_progress(0.0);
                    p.set_archive_status(words.get("Extraction stopped").into());
                    p.set_archive_done_dir("".into());
                }
                Err(err) => {
                    p.set_archive_progress(0.0);
                    p.set_archive_status(
                        words
                            .with("Extraction failed: {why}", &[("why", &err.to_string())])
                            .into(),
                    );
                    p.set_archive_done_dir("".into());
                }
            }
        });
    });
}

fn clear_job(id: u64) {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|j| j.id == id) {
        *guard = None;
    }
}
