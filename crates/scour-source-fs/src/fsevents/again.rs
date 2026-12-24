//! What the system could not hand over in time, read from its record.
//!
//! In a build changes come faster than FSEvents passes them on: it keeps a few
//! hundred for a listener and says only that some were lost. All are written
//! down, so the record is read from the loss on, by a second stream beside the
//! first. What there was when that one was opened comes whole, however slowly it
//! is taken; what comes later is told by the first as well, or lost again.

use super::*;

/// From the word of a loss to the reading: what is lost right after comes with
/// it, and a long burst has one a second. Opening it costs the system 5 to 25 ms.
const GATHERED: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 1_000 });

/// How often a reading is asked for what it has.
const ASKED: Duration = Duration::from_millis(10);

/// How long it may say nothing before it is given up on.
const SILENT: Duration = Duration::from_secs(60);

/// Read again besides, in numbers of the record: two changes made at one moment
/// may be told of the other way round, 15 numbers apart at most in 30,000.
const SLACK: FSEventStreamEventId = 4_096;

/// Changes known as told while something is lost; past it some are looked at twice.
const KNOWN: usize = 1 << 17;

/// The number of the last change there was.
pub(super) fn latest() -> FSEventStreamEventId {
    // SAFETY: takes nothing and reads a counter.
    unsafe { FSEventsGetCurrentEventId() }
}

/// The record from a loss up to where it was when the reading began.
pub(super) struct Reading {
    /// Dropped before the stream, which waits for what it hands over to be taken.
    events: Receiver<Heeded>,
    upto: FSEventStreamEventId,
    /// When it last said something.
    heard: Instant,
    _stream: Stream,
}

impl Reader {
    /// Whether this says that changes were lost which the record has.
    fn is_in_the_record(&self, flags: FSEventStreamEventFlags) -> bool {
        self.readable && flags & (NOT_PASSED_ON | NEVER_SEEN) == NOT_PASSED_ON
    }

    /// Take note of what the stream says. `false` where there is nothing new in it.
    pub(super) fn is_news(&mut self, heeded: &Heeded) -> bool {
        if self.is_in_the_record(heeded.flags) {
            self.note_the_loss();
            return false;
        }
        if heeded.flags & HISTORY_DONE != 0 {
            return false;
        }
        self.read_to = self.read_to.max(heeded.id);
        (self.lost.is_none() && self.reading.is_none()) || self.is_first(heeded)
    }

    /// Whether this, read from the record, is a change nobody told of. The record
    /// has no mount but its own disk's, under `/`: nothing changed by that.
    pub(super) fn is_missed(&mut self, heeded: &Heeded) -> bool {
        let is_change = heeded.flags & (HISTORY_DONE | MOUNT) == 0;
        is_change && !self.is_in_the_record(heeded.flags) && self.is_first(heeded)
    }

    /// Whether neither stream has said this before. The flags go with the number:
    /// what is said of a path in turn the record joins under the last one's.
    fn is_first(&mut self, heeded: &Heeded) -> bool {
        let said = (heeded.id, heeded.flags);
        if self.told.len() < KNOWN {
            self.told.insert(said)
        } else {
            !self.told.contains(&said)
        }
    }

    fn note_the_loss(&mut self) {
        if self.lost.is_none() {
            // All before was told, or comes with the reading there is.
            let upto = self.reading.as_ref().map_or(0, |reading| reading.upto);
            let known = self.read_to.max(upto).saturating_sub(SLACK);
            self.lost = Some((known, Instant::now() + GATHERED));
        }
        if !std::mem::replace(&mut self.said, true) {
            scour_core::note!(
                "scourd: changes came faster than macOS passes them on; they are read from its record"
            );
        }
    }

    /// How long to wait for the next change before there is something to see to.
    pub(super) fn rest(&self) -> Duration {
        match self.lost {
            _ if self.reading.is_some() => ASKED,
            Some((_, due)) => due.saturating_duration_since(Instant::now()),
            None => REST,
        }
    }

    /// Begin the reading that is due.
    pub(super) fn read_lost(&mut self) {
        let due = |lost: &(_, Instant)| self.reading.is_none() && lost.1 <= Instant::now();
        let Some((from, _)) = self.lost.filter(due) else {
            return;
        };
        self.lost = None;
        let roots: Vec<PathBuf> = self.roots.iter().map(|(real, _)| real.clone()).collect();
        let (queue, events) = sync_channel(TOGETHER);
        // Asked before it is opened: up to here it leaves nothing out.
        let upto = latest();
        let Some(stream) = Stream::open(&roots, from, queue) else {
            return self.walk_everything();
        };
        self.reading = Some(Reading {
            events,
            upto,
            heard: Instant::now(),
            _stream: stream,
        });
    }

    /// At the end of a watch, what was lost and not read is the next one's: it reads
    /// on from the position kept. Where it will not, the roots are to be walked.
    pub(super) fn leave(&self) {
        let is_owed = self.lost.is_some() || self.reading.is_some();
        if is_owed && read_on_from(self.kept.as_ref(), self.stamp.as_deref()).is_none() {
            self.walk_everything();
        }
    }

    /// Take what the reading has, leaving out what was told already.
    pub(super) fn read_on(&mut self) {
        let Some(mut reading) = self.reading.take() else {
            return;
        };
        let mut heard: Vec<Heeded> = reading.events.try_iter().take(TOGETHER).collect();
        if !heard.is_empty() {
            reading.heard = Instant::now();
        }
        // Losses it speaks of are of what came after it began, for the other to tell.
        let has_a_hole = |h: &Heeded| h.id <= reading.upto && self.is_in_the_record(h.flags);
        if reading.heard.elapsed() >= SILENT || heard.iter().any(has_a_hole) {
            // Never seen; waiting on for the rest would leave it unread for good.
            self.lost = None;
            self.told = HashSet::new();
            return self.walk_everything();
        }
        let ended = heard.iter().any(|h| h.flags & HISTORY_DONE != 0);
        heard.retain(|h| self.is_missed(h));
        if ended {
            self.read_to = self.read_to.max(reading.upto);
            let from = self
                .lost
                .map_or(FSEventStreamEventId::MAX, |(from, _)| from);
            self.told.retain(|&(id, _)| id > from);
            self.told.shrink_to_fit();
        } else {
            self.reading = Some(reading);
        }
        self.settle(heard);
    }
}
