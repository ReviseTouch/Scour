//! Whose files a search shows: the person's own, or everything indexed. The
//! desktop's switch as a capsule beside the "+", lit for one's own. The
//! service sifts, so it is told; the choice is kept in this phone's file.

use crate::text::Words;
use crate::{Choice, Phone, Read, Setting, State, ask_files, kept, model, with};
use scour_ui::reach;
use slint::ComponentHandle;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Choices so far: one told late does not undo a newer one.
static CHOSEN: AtomicU64 = AtomicU64::new(0);
static TELLING: Mutex<()> = Mutex::new(());

pub(crate) fn wire(w: &Phone) {
    let weak = w.as_weak();
    w.on_own_tapped(move || {
        if let Some(w) = weak.upgrade() {
            let own = with(|s| s.settings.own).unwrap_or(false);
            choose(&w, !own);
        }
    });
    let weak = w.as_weak();
    w.on_pick_reach(move |i| {
        if let Some(w) = weak.upgrade() {
            choose(&w, i == 0);
        }
    });
}

fn choose(w: &Phone, own: bool) {
    with(|s| {
        s.settings.own = own;
        s.settings.save(&s.home);
        // Other files to read inside: counted anew.
        s.read = Read::default();
    });
    draw(w);
    tell(w);
}

fn change(own: bool) -> scour_settings::Change {
    scour_settings::Change {
        reach: Some(if own { "mine" } else { "" }.to_owned()),
        ..Default::default()
    }
}

/// The service told on a thread, and the list asked again once it has taken
/// it: when the choice changes, and at each start.
pub(crate) fn tell(w: &Phone) {
    let Some(own) = with(|s| s.settings.own) else {
        return;
    };
    let asked = CHOSEN.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let newest = || CHOSEN.load(Ordering::SeqCst) == asked;
        let taken = {
            let _one = TELLING.lock();
            kept::tell(&change(own), newest)
        };
        if taken && newest() {
            let _ = weak.upgrade_in_event_loop(|w| ask_files(&w));
        }
    });
}

/// The same on this thread, for a picture with no event loop.
#[cfg(not(target_os = "android"))]
pub(crate) fn tell_now() {
    if let Some(own) = with(|s| s.settings.own) {
        kept::tell(&change(own), || true);
    }
}

/// The capsule, the settings' row, and the way to the whole system's files
/// where none of one's own is found.
pub(crate) fn draw(w: &Phone) {
    with(|s| {
        let [mine, whole] = reach::WORDS.map(|m| s.words.get(m));
        w.set_own_label(mine.as_str().into());
        w.set_own_on(s.settings.own);
        w.set_whole_label(whole.as_str().into());
        w.set_none_own(none_own(s).unwrap_or_default().into());
        w.set_reach(Setting {
            label: s.words.get("Whose files a search shows").into(),
            note: s.words.get(reach::NOTE).into(),
            choices: model(vec![
                Choice {
                    label: mine.into(),
                    on: s.settings.own,
                },
                Choice {
                    label: whole.into(),
                    on: !s.settings.own,
                },
            ]),
        });
    });
}

/// Said in the list's place when it is empty and the whole system's is not.
fn none_own(s: &State) -> Option<String> {
    let e = s.elsewhere.filter(|e| e.total > 0 && s.total == 0)?;
    let n = reach::count(e.total, e.capped, |n| s.words.grouped(n));
    Some(s.words.with(reach::SAID, &[("n", &n)]))
}

/// The status line's part: how many the whole system holds, one's own among
/// them. None where nothing is left out.
pub(crate) fn whole(
    t: &Words,
    (total, capped): (u64, bool),
    left_out: Option<scour_core::Elsewhere>,
) -> Option<String> {
    let e = left_out.filter(|e| e.total > 0)?;
    let n = reach::count(total + e.total, capped || e.capped, |n| t.grouped(n));
    Some(t.with("{n} in the whole system", &[("n", &n)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::Elsewhere;

    #[test]
    fn the_whole_system_is_counted_with_ones_own() {
        let t = Words::new("en");
        let left = |total, capped| Some(Elsewhere { total, capped });
        let said = |own, e| whole(&t, own, e);
        assert_eq!(
            said((12, false), left(340, false)).as_deref(),
            Some("352 in the whole system")
        );
        // Either count stopped: at least that many.
        assert_eq!(
            said((12, false), left(500, true)).as_deref(),
            Some("512+ in the whole system")
        );
        // Nothing left out, or the whole system shown already.
        assert_eq!(said((12, false), left(0, false)), None);
        assert_eq!(said((12, false), None), None);
    }

    #[test]
    fn the_service_is_told_its_own_words() {
        let mut kept = scour_settings::Settings::default();
        change(true).apply(&mut kept);
        assert!(kept.own_only());
        change(false).apply(&mut kept);
        assert!(!kept.own_only());
    }
}
