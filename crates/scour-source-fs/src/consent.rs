//! Places a Mac asks the person about before a program may read them.
//!
//! The first `opendir` of Desktop, Documents, Downloads, iCloud Drive, a music,
//! TV or photo library or another volume puts a question on the screen, and the
//! thread that asked sleeps until it is answered. A walker thread asleep there keeps the
//! walk from ending, so nothing it found is swept and the source never counts
//! as walked; a watcher thread asleep there hears nothing more. On the first
//! Mac this ran on (17 December) the walk stood still behind Documents, then
//! Downloads, the photo library and Desktop, each until someone clicked.
//!
//! So such a place is asked first on a thread of its own, and waited for a
//! moment. Answered, yes or no, and the walk goes in as anywhere else: a no is
//! a refusal it already reports. Still asking, and the walk takes the folder
//! without going into it and spares what the index holds under it. The answer
//! walks it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

/// How long a place is given to answer before it counts as asking. An answered
/// one comes back from `tccd` in milliseconds; a question on the screen does not
/// come back at all, so there is nothing between to measure.
#[cfg(target_os = "macos")]
const WAIT: Duration = Duration::from_millis(250);

/// Told of a place whose question has just been answered, after a walk went
/// around it.
pub(crate) type Heard = dyn Fn(&Path) + Send + Sync;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Its probe is out, and someone is waiting the moment for it.
    Probing,
    /// Its probe is out and outlived the moment: a question is on the screen.
    Asking,
    /// Its probe came back. What the answer was the walk finds out for itself.
    Answered,
}

pub(crate) struct Asking {
    /// The places themselves.
    fixed: Vec<PathBuf>,
    /// Folders in which every directory asks, down to a depth.
    within: Vec<(PathBuf, usize)>,
    /// A directory with one of these extensions asks wherever it is.
    extensions: &'static [&'static str],
    /// Whether each volume under `/Volumes` asks.
    volumes: bool,
    /// The question: returns once the person has answered, or at once if they have.
    probe: Arc<dyn Fn(&Path) + Send + Sync>,
    wait: Duration,
    state: Mutex<HashMap<PathBuf, State>>,
    turned: Condvar,
    /// Weak: a watcher that has stopped is not told.
    heard: Mutex<Vec<Weak<Heard>>>,
}

impl std::fmt::Debug for Asking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asking")
            .field("fixed", &self.fixed)
            .finish()
    }
}

/// The places in somebody's home that ask by their own path, and the folders in
/// which any may: `(folder, how deep)`. The Music and TV libraries lie in Music
/// and Movies under names the language and the version choose, and the Library
/// has a guarded folder for each of a dozen services. Each also by the data
/// volume's own path, where a walk of the whole disk meets it a second time.
// Only a Mac has places, and the tests.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn of_home(home: &Path) -> (Vec<PathBuf>, Vec<(PathBuf, usize)>) {
    let data = Path::new("/System/Volumes/Data").join(home.strip_prefix("/").unwrap_or(home));
    let homes = [home, data.as_path()];
    let fixed = homes
        .iter()
        .flat_map(|h| ["Desktop", "Documents", "Downloads"].map(|p| h.join(p)))
        .collect();
    let within = homes
        .iter()
        .flat_map(|h| {
            [("Music", 2), ("Movies", 2), ("Pictures", 2), ("Library", 1)]
                .map(|(p, deep)| (h.join(p), deep))
        })
        .collect();
    (fixed, within)
}

/// This process's places, if its system asks about any. One for the process,
/// because that is what an answer is for.
pub(crate) fn system() -> Option<Arc<Asking>> {
    #[cfg(target_os = "macos")]
    {
        static ONE: std::sync::OnceLock<Option<Arc<Asking>>> = std::sync::OnceLock::new();
        ONE.get_or_init(|| {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            let probe = |p: &Path| {
                let _ = std::fs::read_dir(p);
            };
            Some(Arc::new(Asking::new(
                of_home(&home),
                &["photoslibrary"],
                true,
                Arc::new(probe),
                WAIT,
            )))
        })
        .clone()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

impl Asking {
    // Only a Mac has places, and the tests.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn new(
        (fixed, within): (Vec<PathBuf>, Vec<(PathBuf, usize)>),
        extensions: &'static [&'static str],
        volumes: bool,
        probe: Arc<dyn Fn(&Path) + Send + Sync>,
        wait: Duration,
    ) -> Self {
        Self {
            fixed,
            within,
            extensions,
            volumes,
            probe,
            wait,
            state: Mutex::new(HashMap::new()),
            turned: Condvar::new(),
            heard: Mutex::new(Vec::new()),
        }
    }

    /// Whether `dir` is one of the places, by its path alone. Asked of every
    /// directory a walk meets, so it reads no disk and takes no lock.
    pub(crate) fn is_place(&self, dir: &Path) -> bool {
        self.fixed.iter().any(|p| p.as_os_str() == dir.as_os_str())
            || self.within.iter().any(|(f, deep)| inside(dir, f, *deep))
            || dir.extension().is_some_and(|e| {
                self.extensions
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(std::ffi::OsStr::new(x)))
            })
            || (self.volumes && dir.parent() == Some(Path::new("/Volumes")))
    }

    /// Whether something at `path` must be left alone for now: it is a place,
    /// or inside one, that is still asking.
    pub(crate) fn holds(self: &Arc<Self>, path: &Path) -> bool {
        path.ancestors().any(|p| self.is_place(p) && !self.ready(p))
    }

    /// Whether `place` may be read without waiting for anyone. The first time,
    /// asked on a thread of its own and waited for a moment.
    pub(crate) fn ready(self: &Arc<Self>, place: &Path) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return true;
        };
        match state.get(place) {
            Some(State::Answered) => return true,
            Some(State::Asking) => return false,
            Some(State::Probing) => {}
            None => {
                state.insert(place.to_owned(), State::Probing);
                let me = Arc::clone(self);
                let at = place.to_owned();
                let spawned = std::thread::Builder::new()
                    .name("scour-asking".into())
                    .spawn(move || me.answered(&at));
                // No thread, no question of our own: the walk asks as it used to.
                if spawned.is_err() {
                    state.remove(place);
                    return true;
                }
            }
        }
        let Ok((mut state, _)) = self
            .turned
            .wait_timeout_while(state, self.wait, |s| s.get(place) == Some(&State::Probing))
        else {
            return true;
        };
        match state.get(place) {
            Some(State::Answered) => true,
            _ => {
                if state.insert(place.to_owned(), State::Asking) != Some(State::Asking) {
                    scour_core::note!(
                        "scourd: macOS is asking whether Scour may read {}; it is walked once that is answered",
                        place.display()
                    );
                }
                false
            }
        }
    }

    /// Be told of each place answered after a walk went around it, for as long
    /// as `heard` is kept.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub(crate) fn on_answer(&self, heard: &Arc<Heard>) {
        if let Ok(mut all) = self.heard.lock() {
            all.retain(|h| h.strong_count() > 0);
            all.push(Arc::downgrade(heard));
        }
    }

    /// The probe's thread: ask, and say so when it comes back.
    fn answered(&self, place: &Path) {
        (self.probe)(place);
        let went_around = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            let before = state.insert(place.to_owned(), State::Answered);
            self.turned.notify_all();
            before == Some(State::Asking)
        };
        // Answered inside the moment, nobody went around it.
        if !went_around {
            return;
        }
        scour_core::note!("scourd: {} was answered; walking it", place.display());
        let heard: Vec<Arc<Heard>> = self
            .heard
            .lock()
            .map(|all| all.iter().filter_map(Weak::upgrade).collect())
            .unwrap_or_default();
        for h in heard {
            h(place);
        }
    }
}

/// Whether `dir` lies in `folder`, at most `deep` levels down. By its bytes: a
/// walk asks this of every directory, and nearly every answer is no.
fn inside(dir: &Path, folder: &Path, deep: usize) -> bool {
    let (dir, folder) = (dir.as_os_str(), folder.as_os_str());
    dir.as_encoded_bytes()
        .strip_prefix(folder.as_encoded_bytes())
        .and_then(|rest| rest.strip_prefix(b"/"))
        .is_some_and(|rest| rest.iter().filter(|&&b| b == b'/').count() < deep)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WAIT_IN_TESTS: Duration = Duration::from_millis(50);

    /// A question nobody answers until [`Gate::open`].
    #[derive(Default)]
    pub(crate) struct Gate {
        open: Mutex<bool>,
        turned: Condvar,
        pub(crate) asked: AtomicUsize,
    }

    impl Gate {
        pub(crate) fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.turned.notify_all();
        }

        pub(crate) fn asking(gate: &Arc<Gate>, fixed: Vec<PathBuf>) -> Arc<Asking> {
            let g = Arc::clone(gate);
            let probe = move |_: &Path| {
                g.asked.fetch_add(1, Ordering::SeqCst);
                let open = g.open.lock().unwrap();
                drop(g.turned.wait_while(open, |o| !*o).unwrap());
            };
            Arc::new(Asking::new(
                (fixed, Vec::new()),
                &["photoslibrary"],
                true,
                Arc::new(probe),
                WAIT_IN_TESTS,
            ))
        }
    }

    #[test]
    fn a_place_is_known_by_its_path_its_extension_or_its_volume() {
        let a = Gate::asking(&Arc::default(), vec![PathBuf::from("/u/h/Documents")]);
        assert!(a.is_place(Path::new("/u/h/Documents")));
        assert!(!a.is_place(Path::new("/u/h/Documents/x")));
        assert!(!a.is_place(Path::new("/u/h/Documents2")));
        assert!(a.is_place(Path::new("/u/h/Pictures/Photos Library.photoslibrary")));
        assert!(a.is_place(Path::new("/x/Old.PhotosLibrary")));
        assert!(a.is_place(Path::new("/Volumes/USB")));
        assert!(!a.is_place(Path::new("/Volumes")));
        assert!(!a.is_place(Path::new("/Volumes/USB/DCIM")));
    }

    // Windows joins a path with its own separator.
    #[cfg(not(windows))]
    #[test]
    fn a_home_s_places_are_known_by_both_of_its_paths() {
        let quiet = Arc::new(|_: &Path| {});
        let a = Asking::new(
            of_home(Path::new("/Users/h")),
            &[],
            true,
            quiet,
            WAIT_IN_TESTS,
        );
        for home in ["/Users/h", "/System/Volumes/Data/Users/h"] {
            let at = |p: &str| a.is_place(&Path::new(home).join(p));
            for p in [
                "Desktop",
                "Music/Music",
                "Movies/TV/TV Library.tvlibrary",
                "Library/Mobile Documents",
                "Library/Photos",
            ] {
                assert!(at(p), "{home}/{p}");
            }
            for p in [
                "Music",
                "Library",
                "Desktop/x",
                "Music/Music/Media/a song",
                "Library/Caches/x",
                "Musical/x",
            ] {
                assert!(!at(p), "{home}/{p}");
            }
        }
        assert!(!a.is_place(Path::new("/Users/other/Music/Music")));
    }

    #[test]
    fn a_question_on_the_screen_is_waited_for_once_and_its_answer_is_heard() {
        let gate = Arc::new(Gate::default());
        let place = PathBuf::from("/u/h/Documents");
        let a = Gate::asking(&gate, vec![place.clone()]);
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        let heard: Arc<Heard> = Arc::new(move |p: &Path| t.lock().unwrap().push(p.to_owned()));
        a.on_answer(&heard);

        let began = std::time::Instant::now();
        assert!(!a.ready(&place));
        assert!(a.holds(&place.join("deep/file")));
        assert!(!a.holds(Path::new("/u/h/Music/file")));
        assert!(began.elapsed() < Duration::from_secs(2));
        // Asked once, however many times it is waited on.
        assert_eq!(gate.asked.load(Ordering::SeqCst), 1);

        gate.open();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while told.lock().unwrap().is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*told.lock().unwrap(), vec![place.clone()]);
        assert!(a.ready(&place));
        assert!(!a.holds(&place.join("deep/file")));
    }

    #[test]
    fn a_place_answered_inside_the_moment_is_read_and_nobody_is_told() {
        let gate = Arc::new(Gate::default());
        gate.open();
        let place = PathBuf::from("/u/h/Desktop");
        let a = Gate::asking(&gate, vec![place.clone()]);
        let told = Arc::new(AtomicUsize::new(0));
        let t = Arc::clone(&told);
        let heard: Arc<Heard> = Arc::new(move |_: &Path| {
            t.fetch_add(1, Ordering::SeqCst);
        });
        a.on_answer(&heard);
        assert!(a.ready(&place));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(told.load(Ordering::SeqCst), 0);
    }
}
