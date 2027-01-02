//! The extractor processes: started when first needed, one document at a
//! time each, bounded from outside, started again when one dies or hangs.

use std::io::{BufReader, BufWriter};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use scour_extract::wire::{self, Answer};

/// A document taking longer than this is given up and its reader killed.
pub(crate) const PER_FILE: Duration = Duration::from_secs(30);
/// An extractor idle this long is let go: a library keeps what it parsed,
/// and four idle readers held 430 MB between two searches.
const IDLE: Duration = Duration::from_secs(20);
/// Memory an extractor may take: address space on Linux, committed memory on
/// Windows, its footprint on a Mac, which refuses a limit on address space.
const MEMORY: u64 = 2 << 30;
/// Text sent back at most, and never more than this many times the input.
const TEXT_CAP: u64 = 256 << 20;
const RATIO: u64 = 100;

struct Worker {
    child: Child,
    input: BufWriter<ChildStdin>,
    answers: Receiver<std::io::Result<Answer>>,
}

pub(crate) struct Pool {
    exe: PathBuf,
    most: usize,
    held: Arc<Held>,
}

/// The idle workers with when each came back, how many there are in all,
/// and whether somebody is watching for idle ones.
struct Held {
    idle: Mutex<Idle>,
    freed: Condvar,
}

struct Idle {
    workers: Vec<(Worker, Instant)>,
    count: usize,
    reaping: bool,
}

impl Pool {
    /// At most `most` processes of the extractor at `exe`.
    pub(crate) fn new(exe: PathBuf, most: usize) -> Pool {
        let idle = Idle {
            workers: Vec::new(),
            count: 0,
            reaping: false,
        };
        let held = Arc::new(Held {
            idle: Mutex::new(idle),
            freed: Condvar::new(),
        });
        Pool {
            exe,
            most: most.max(1),
            held,
        }
    }

    /// The text of a document's `bytes`; `extension` tells `.doc` from `.xls`.
    /// None when no reader could be started, which says nothing of the document.
    pub(crate) fn extract(&self, extension: &str, bytes: &[u8]) -> Option<Answer> {
        let cap = cap_for(bytes.len());
        let mut anew = false;
        loop {
            let (mut worker, waited) = self.take(anew)?;
            let answer = match wire::write_request(&mut worker.input, extension, cap, bytes) {
                Ok(()) => wait(&worker.answers, worker.child.id(), MEMORY),
                Err(e) => Ok(Err(e)),
            };
            return Some(match answer {
                Ok(Ok(mut answer)) => {
                    self.give_back(worker);
                    // Held to the bound here too: the extractor is not trusted to.
                    if let Answer::Words(words) = &mut answer {
                        cut(words, cap as usize);
                    }
                    answer
                }
                // Dead, or speaking nonsense. One that had been waiting may have
                // died there, of nothing in this document: a new one says.
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    self.lose(worker);
                    if waited {
                        anew = true;
                        continue;
                    }
                    Answer::Failed("the extractor stopped".into())
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.lose(worker);
                    Answer::Failed("the extractor took too long".into())
                }
            });
        }
    }

    /// A reader, and whether it had been waiting for work. `anew` asks for one
    /// just started, in the place of a waiting one when there is no other.
    fn take(&self, anew: bool) -> Option<(Worker, bool)> {
        let mut idle = self.held.idle.lock();
        loop {
            if let Some((worker, _)) = idle.workers.pop() {
                if !anew {
                    return Some((worker, true));
                }
                drop(idle);
                end(worker);
                return self.started();
            }
            if idle.count < self.most {
                idle.count += 1;
                drop(idle);
                return self.started();
            }
            self.held.freed.wait(&mut idle);
        }
    }

    /// A reader started in a place already counted; the place is given up, and
    /// whoever waits for one told, when it does not start.
    fn started(&self) -> Option<(Worker, bool)> {
        let started = start(&self.exe);
        if started.is_none() {
            self.held.idle.lock().count -= 1;
            self.held.freed.notify_one();
        }
        started.map(|worker| (worker, false))
    }

    fn give_back(&self, worker: Worker) {
        let mut idle = self.held.idle.lock();
        idle.workers.push((worker, Instant::now()));
        if !idle.reaping {
            idle.reaping = true;
            let held = Arc::clone(&self.held);
            let _ = std::thread::Builder::new()
                .name("scourd-extractor-reaper".into())
                .spawn(move || reap(&held));
        }
        drop(idle);
        self.held.freed.notify_one();
    }

    fn lose(&self, worker: Worker) {
        end(worker);
        self.held.idle.lock().count -= 1;
        self.held.freed.notify_one();
    }
}

/// The answer, waited for at most [`PER_FILE`].
#[cfg(not(target_os = "macos"))]
fn wait<T>(answers: &Receiver<T>, _pid: u32, _most: u64) -> Result<T, RecvTimeoutError> {
    answers.recv_timeout(PER_FILE)
}

/// The answer, waited for at most [`PER_FILE`], the process at `pid` measured
/// ten times a second meanwhile. Past `most` bytes it is given up as one that
/// stopped; the caller ends it.
#[cfg(target_os = "macos")]
fn wait<T>(answers: &Receiver<T>, pid: u32, most: u64) -> Result<T, RecvTimeoutError> {
    let until = Instant::now() + PER_FILE;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match answers.recv_timeout(left.min(Duration::from_millis(100))) {
            Err(RecvTimeoutError::Timeout) if left.is_zero() => {
                return Err(RecvTimeoutError::Timeout);
            }
            Err(RecvTimeoutError::Timeout) => {
                if footprint(pid).is_some_and(|held| held > most) {
                    return Err(RecvTimeoutError::Disconnected);
                }
            }
            done => return done,
        }
    }
}

/// What the process holds of the machine's memory, as Activity Monitor counts it.
#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> Option<u64> {
    // SAFETY: a zeroed `rusage_info_v0` is valid, and the flavour names its layout.
    unsafe {
        let mut info: libc::rusage_info_v0 = std::mem::zeroed();
        let to = (&raw mut info).cast::<libc::rusage_info_t>();
        (libc::proc_pid_rusage(pid as libc::c_int, libc::RUSAGE_INFO_V0, to) == 0)
            .then_some(info.ri_phys_footprint)
    }
}

/// Every idle worker past [`IDLE`] is ended; the thread itself ends when
/// none is left, so a service with nothing to read runs no thread for it.
fn reap(held: &Held) {
    loop {
        std::thread::sleep(IDLE / 2);
        let mut idle = held.idle.lock();
        let (old, young): (Vec<_>, Vec<_>) = std::mem::take(&mut idle.workers)
            .into_iter()
            .partition(|(_, back)| back.elapsed() >= IDLE);
        idle.workers = young;
        idle.count -= old.len();
        let done = idle.workers.is_empty();
        if done {
            idle.reaping = false;
        }
        drop(idle);
        for (w, _) in old {
            end(w);
        }
        if done {
            return;
        }
    }
}

fn end(mut worker: Worker) {
    let _ = worker.child.kill();
    let _ = worker.child.wait();
}

impl Drop for Pool {
    fn drop(&mut self) {
        for (w, _) in self.held.idle.lock().workers.drain(..) {
            end(w);
        }
    }
}

/// Text allowed back for a document of `len` bytes: a hundred times its
/// size, at least a megabyte, at most [`TEXT_CAP`].
fn cap_for(len: usize) -> u64 {
    TEXT_CAP.min((len as u64).saturating_mul(RATIO).max(1 << 20))
}

fn cut(text: &mut String, cap: usize) {
    if text.len() > cap {
        let mut at = cap;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        text.truncate(at);
    }
}

fn start(exe: &PathBuf) -> Option<Worker> {
    let mut command = Command::new(exe);
    // Nothing of the service's environment: no variable may switch a
    // library's feature on, and no path of the person's is passed along.
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    bound(&mut command);
    let mut child = command.spawn().ok()?;
    #[cfg(windows)]
    job::confine(&child);
    let input = BufWriter::new(child.stdin.take()?);
    let mut output = BufReader::new(child.stdout.take()?);
    let (tell, answers) = channel();
    std::thread::Builder::new()
        .name("scourd-extractor".into())
        .spawn(move || {
            loop {
                let answer = wire::read_answer(&mut output);
                let end = answer.is_err();
                if tell.send(answer).is_err() || end {
                    break;
                }
            }
        })
        .ok()?;
    Some(Worker {
        child,
        input,
        answers,
    })
}

#[cfg(unix)]
fn bound(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: between fork and exec only async-signal-safe calls are made.
    unsafe {
        command.pre_exec(|| {
            // Its address space; on Android the memory it writes, since the
            // allocator there reserves 8 GB of address space at the start and
            // dies under the bound. A Mac answers `EINVAL`; there [`wait`]
            // does the measuring.
            #[cfg(not(target_os = "macos"))]
            {
                let limit = libc::rlimit {
                    rlim_cur: MEMORY as _,
                    rlim_max: MEMORY as _,
                };
                #[cfg(not(target_os = "android"))]
                libc::setrlimit(libc::RLIMIT_AS, &limit);
                #[cfg(target_os = "android")]
                libc::setrlimit(libc::RLIMIT_DATA, &limit);
            }
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn bound(_command: &mut Command) {}

/// A job object that holds the extractor to its memory and to one process, and
/// kills it with the service.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle as _;
    use std::process::Child;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    pub(super) fn confine(child: &Child) {
        // SAFETY: a fresh job, filled in and handed the child; the job's handle
        // is kept for the life of the service, so the limit outlives the call.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            // Itself: a document that takes it over starts no program.
            info.BasicLimitInformation.ActiveProcessLimit = 1;
            info.ProcessMemoryLimit = super::MEMORY as usize;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, child.as_raw_handle());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_back_is_held_to_its_ratio_and_ceiling() {
        assert_eq!(cap_for(10), 1 << 20);
        assert_eq!(cap_for(100 << 10), 100 * (100 << 10));
        assert_eq!(cap_for(64 << 20), TEXT_CAP);
        let mut s = "ğ".repeat(10);
        cut(&mut s, 5);
        assert_eq!(s, "ğğ");
    }

    /// A reader that never answers is given up once it holds more than it may,
    /// and not while it holds less.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_reader_past_its_memory_is_not_waited_for() {
        let mut child = Command::new("/bin/sleep").arg("60").spawn().expect("sleep");
        let (tell, answers) = channel::<u8>();
        let began = Instant::now();
        let over = wait(&answers, child.id(), 1);
        let took = began.elapsed();
        tell.send(7).expect("send");
        let under = wait(&answers, child.id(), MEMORY);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(over, Err(RecvTimeoutError::Disconnected));
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert_eq!(under, Ok(7));
    }

    #[test]
    fn a_missing_extractor_fails_the_document_not_the_service() {
        let pool = Pool::new("/nonexistent/scour-extractor".into(), 2);
        assert_eq!(pool.extract("pdf", b"%PDF"), None);
        assert_eq!(pool.extract("pdf", b"%PDF"), None);
    }

    /// Readers made of shell: each takes one request of this size, `pdf` and
    /// four bytes, and does as `then` says.
    #[cfg(unix)]
    fn pool_of(dir: &std::path::Path, then: &str) -> Pool {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join("reader");
        let script = format!("#!/bin/sh\n/usr/bin/head -c 31 >/dev/null\n{then}\n");
        std::fs::write(&exe, script).expect("script");
        std::fs::set_permissions(&exe, PermissionsExt::from_mode(0o755)).expect("mode");
        Pool::new(exe, 1)
    }

    /// One the system ended while it waited is not the next document's fault.
    #[cfg(unix)]
    #[test]
    fn a_reader_that_died_waiting_is_replaced_and_the_document_read() {
        let dir = tempfile::tempdir().expect("dir");
        // `NoText`, and gone.
        let pool = pool_of(dir.path(), r"printf '\001\000\000\000\000\000\000\000\000'");
        for _ in 0..3 {
            assert_eq!(pool.extract("pdf", b"%PDF"), Some(Answer::NoText));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_document_that_ends_its_reader_fails_once_and_holds_nobody_up() {
        let dir = tempfile::tempdir().expect("dir");
        let pool = pool_of(dir.path(), "exit 1");
        for _ in 0..3 {
            assert!(matches!(
                pool.extract("pdf", b"%PDF"),
                Some(Answer::Failed(_))
            ));
        }
        assert_eq!(pool.held.idle.lock().count, 0);
    }
}
