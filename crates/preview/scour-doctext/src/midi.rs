//! A MIDI song (`.mid`, `.kar`, `.rmi`) as a flow: its notes drawn as a
//! piano roll — time across, pitch up, a colour a channel, drums grey — its
//! length, tempo, metre and key, the instruments it calls for, its tracks,
//! and a karaoke file's words. Read event by event; nothing is played.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::canvas::{COLOURS, Canvas, GROUND, LINE};
use crate::facts::{Facts, duration, listed};

const WIDTH: u32 = 960;
const EM: f32 = 13.0;
const MOST_NOTES: usize = 400_000;
const MOST_LYRICS: usize = 20_000;

#[derive(Clone, Copy)]
struct Note {
    start: u64,
    end: u64,
    key: u8,
    velocity: u8,
    channel: u8,
}

#[derive(Default)]
struct Track {
    name: Option<String>,
    notes: usize,
    channels: u16,
    programs: Vec<u8>,
}

#[derive(Default)]
struct Song {
    format: u16,
    division: u16,
    smpte: bool,
    tracks: Vec<Track>,
    notes: Vec<Note>,
    /// Tick and microseconds a quarter note.
    tempos: Vec<(u64, u32)>,
    /// Tick, numerator and denominator.
    metres: Vec<(u64, u8, u8)>,
    keys: Vec<(i8, bool)>,
    /// Program per channel, first heard.
    programs: [Option<u8>; 16],
    texts: Vec<String>,
    copyright: Option<String>,
    lyrics: String,
    karaoke: String,
    karaoke_file: bool,
    end: u64,
    cut: bool,
}

pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    // A RIFF wrapper's song, or the song itself.
    let start =
        memchr::memmem::find(&bytes[..bytes.len().min(64)], b"MThd").ok_or("not a MIDI song")?;
    let song = read(&bytes[start..])?;
    if song.notes.is_empty() && song.tracks.is_empty() {
        return Err("no tracks in it".into());
    }
    let mut b = Builder::default();
    let title = song
        .tracks
        .first()
        .and_then(|t| t.name.clone())
        .filter(|n| !n.trim().is_empty());
    if let Some(t) = &title {
        b.heading(2);
        b.words(t.trim(), false);
        b.end_heading();
    }
    let seconds = song.seconds(song.end);
    b.caption(&format!(
        "MIDI · {} · {} notes",
        duration(seconds),
        scour_mesh::grouped(song.notes.len())
    ));
    if let Some(png) = song.roll() {
        b.picture(&png.0, Some((png.1 as f32 / EM, png.2 as f32 / EM)));
    }

    let mut f = Facts::default();
    f.put("Length", duration(seconds));
    f.put("Tempo", song.tempo());
    if let Some(&(_, n, d)) = song.metres.first() {
        let more = if song.metres.iter().any(|m| (m.1, m.2) != (n, d)) {
            ", changing"
        } else {
            ""
        };
        f.put("Time signature", format!("{n}/{d}{more}"));
    }
    if let Some(&(sf, minor)) = song.keys.first() {
        f.put("Key", key_name(sf, minor));
    }
    f.put("Notes", crate::facts::number(song.notes.len()));
    let mut instruments: Vec<String> = Vec::new();
    for (ch, p) in song.programs.iter().enumerate() {
        if ch == 9 {
            continue;
        }
        if let Some(p) = p {
            let name = GM[usize::from(*p & 0x7f)].to_owned();
            if !instruments.contains(&name) {
                instruments.push(name);
            }
        }
    }
    if song.notes.iter().any(|n| n.channel == 9) {
        instruments.push("Drums".into());
    }
    f.put("Instruments", instruments.join(", "));
    f.put("Copyright", song.copyright.clone().unwrap_or_default());
    if !song.karaoke_file {
        f.put("Text", song.texts.join("\n"));
    }
    f.put(
        "Format",
        format!(
            "type {} · {} tracks · {}",
            song.format,
            song.tracks.len(),
            if song.smpte {
                "timed in frames".to_owned()
            } else {
                format!("{} ticks a quarter note", song.division)
            }
        ),
    );
    f.draw(&mut b);

    let rows: Vec<Vec<String>> = song
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.notes > 0 || t.name.is_some())
        .map(|(i, t)| {
            let channels: Vec<String> = (0..16)
                .filter(|c| t.channels & (1 << c) != 0)
                .map(|c| (c + 1).to_string())
                .collect();
            let instrument = if t.channels & (1 << 9) != 0 && t.channels.count_ones() == 1 {
                "Drums".to_owned()
            } else {
                t.programs
                    .first()
                    .map(|p| GM[usize::from(*p & 0x7f)].to_owned())
                    .unwrap_or_default()
            };
            vec![
                (i + 1).to_string(),
                t.name.clone().unwrap_or_default(),
                instrument,
                channels.join(", "),
                scour_mesh::grouped(t.notes),
            ]
        })
        .collect();
    if rows.len() > 1 {
        listed(
            &mut b,
            &["Track", "Name", "Instrument", "Channel", "Notes"],
            vec![
                Align::Right,
                Align::Left,
                Align::Left,
                Align::Left,
                Align::Right,
            ],
            &rows,
        );
    }
    let words = if !song.lyrics.trim().is_empty() {
        &song.lyrics
    } else if song.karaoke_file {
        &song.karaoke
    } else {
        ""
    };
    if !words.trim().is_empty() {
        b.heading(3);
        b.words("Words", false);
        b.end_heading();
        for para in words.split("\n\n").filter(|p| !p.trim().is_empty()) {
            crate::facts::lines(&mut b, para.trim());
            b.flush();
        }
    }
    if song.cut {
        b.caption(&format!(
            "Read up to {} notes.",
            scour_mesh::grouped(MOST_NOTES)
        ));
    }
    Ok(b.finish())
}

fn read(b: &[u8]) -> Result<Song, String> {
    let len = be32(b, 4).ok_or("cut short")? as usize;
    let format = be16(b, 8).ok_or("cut short")?;
    let count = be16(b, 10).ok_or("cut short")?;
    let division = be16(b, 12).ok_or("cut short")?;
    let mut song = Song {
        format,
        division: division & 0x7fff,
        smpte: division & 0x8000 != 0,
        ..Song::default()
    };
    if song.division == 0 {
        return Err("no time division".into());
    }
    let mut at = 8 + len;
    for _ in 0..count.min(1024) {
        let Some(id) = b.get(at..at + 4) else { break };
        let size = be32(b, at + 4).ok_or("cut short")? as usize;
        let start = at + 8;
        let body = b
            .get(start..start.saturating_add(size).min(b.len()))
            .unwrap_or_default();
        at = start.saturating_add(size);
        if id != b"MTrk" {
            continue;
        }
        let mut track = Track::default();
        song.track(body, &mut track);
        song.tracks.push(track);
    }
    song.tempos.sort_by_key(|t| t.0);
    song.notes.sort_by_key(|n| n.start);
    Ok(song)
}

impl Song {
    fn track(&mut self, b: &[u8], track: &mut Track) {
        let mut at = 0;
        let mut tick: u64 = 0;
        let mut status = 0u8;
        // Notes sounding: key and channel to start tick and velocity.
        let mut on: Vec<(u8, u8, u64, u8)> = Vec::new();
        while at < b.len() {
            let Some((delta, n)) = vlq(&b[at..]) else {
                break;
            };
            at += n;
            tick += delta;
            let Some(&first) = b.get(at) else { break };
            if first >= 0x80 {
                status = first;
                at += 1;
            }
            match status {
                0xff => {
                    let Some(&kind) = b.get(at) else { break };
                    let Some((n, k)) = vlq(&b[at + 1..]) else {
                        break;
                    };
                    let start = at + 1 + k;
                    let data = b.get(start..start + n as usize).unwrap_or_default();
                    at = start + n as usize;
                    self.meta(kind, data, tick, track);
                    if kind == 0x2f {
                        break;
                    }
                    status = 0;
                }
                0xf0 | 0xf7 => {
                    let Some((n, k)) = vlq(&b[at..]) else { break };
                    at += k + n as usize;
                    status = 0;
                }
                0x80..=0xef => {
                    let ch = status & 0x0f;
                    let two = !matches!(status & 0xf0, 0xc0 | 0xd0);
                    let (Some(&d1), d2) = (b.get(at), b.get(at + 1).copied()) else {
                        break;
                    };
                    at += if two { 2 } else { 1 };
                    let d2 = if two { d2.unwrap_or(0) } else { 0 };
                    match status & 0xf0 {
                        0x90 if d2 > 0 => {
                            on.push((d1, ch, tick, d2));
                            track.channels |= 1 << ch;
                        }
                        0x80 | 0x90 => {
                            if let Some(i) = on.iter().position(|&(k, c, _, _)| k == d1 && c == ch)
                            {
                                let (key, channel, start, velocity) = on.remove(i);
                                self.note(Note {
                                    start,
                                    end: tick,
                                    key,
                                    velocity,
                                    channel,
                                });
                                track.notes += 1;
                            }
                        }
                        0xc0 => {
                            if self.programs[usize::from(ch)].is_none() {
                                self.programs[usize::from(ch)] = Some(d1);
                            }
                            if !track.programs.contains(&d1) {
                                track.programs.push(d1);
                            }
                        }
                        _ => {}
                    }
                }
                _ => break,
            }
        }
        for (key, channel, start, velocity) in on {
            self.note(Note {
                start,
                end: tick,
                key,
                velocity,
                channel,
            });
            track.notes += 1;
        }
        self.end = self.end.max(tick);
    }

    fn note(&mut self, n: Note) {
        if self.notes.len() < MOST_NOTES {
            self.notes.push(n);
        } else {
            self.cut = true;
        }
    }

    fn meta(&mut self, kind: u8, data: &[u8], tick: u64, track: &mut Track) {
        let text = || {
            String::from_utf8(data.to_vec()).unwrap_or_else(|_| {
                data.iter()
                    .map(|&c| scour_extract::cp1252_char(c))
                    .collect()
            })
        };
        match kind {
            0x01 => {
                let t = text();
                // A karaoke file's words are text events, its own notes
                // marked with @; it says it is one with `@KMIDI`.
                if t.starts_with("@K") {
                    self.karaoke_file = true;
                } else if !t.starts_with('@') {
                    if self.karaoke.len() < MOST_LYRICS {
                        self.karaoke
                            .push_str(&t.replace('\\', "\n\n").replace('/', "\n"));
                    }
                    if tick == 0 && self.texts.len() < 8 && !t.trim().is_empty() {
                        self.texts.push(t.trim().to_owned());
                    }
                }
            }
            0x02 => self.copyright = Some(text()),
            0x03 if track.name.is_none() => track.name = Some(text().trim().to_owned()),
            0x05 if self.lyrics.len() < MOST_LYRICS => {
                let t = text().replace('\r', "\n");
                self.lyrics.push_str(&t);
            }
            0x51 if data.len() == 3 => {
                let us =
                    (u32::from(data[0]) << 16) | (u32::from(data[1]) << 8) | u32::from(data[2]);
                if us > 0 {
                    self.tempos.push((tick, us));
                }
            }
            0x58 if data.len() >= 2 => {
                self.metres.push((
                    tick,
                    data[0],
                    1u8.checked_shl(u32::from(data[1])).unwrap_or(0),
                ));
            }
            0x59 if data.len() >= 2 => self.keys.push((data[0] as i8, data[1] == 1)),
            _ => {}
        }
    }

    /// A tick's time in seconds, through the tempo changes before it.
    fn seconds(&self, tick: u64) -> f64 {
        if self.smpte {
            return tick as f64 / 1000.0;
        }
        let q = f64::from(self.division);
        let (mut t, mut last, mut us) = (0.0, 0u64, 500_000f64);
        for &(at, tempo) in &self.tempos {
            if at >= tick {
                break;
            }
            t += (at - last) as f64 / q * us / 1e6;
            last = at;
            us = f64::from(tempo);
        }
        t + (tick - last) as f64 / q * us / 1e6
    }

    fn tempo(&self) -> String {
        let bpm = |us: u32| 60_000_000.0 / f64::from(us);
        match self.tempos.as_slice() {
            [] => "120 beats a minute".into(),
            [one] => format!("{:.0} beats a minute", bpm(one.1)),
            all => {
                let lo = all.iter().map(|t| bpm(t.1)).fold(f64::MAX, f64::min);
                let hi = all.iter().map(|t| bpm(t.1)).fold(0.0, f64::max);
                if (hi - lo).abs() < 0.5 {
                    format!("{lo:.0} beats a minute")
                } else {
                    format!("{lo:.0}–{hi:.0} beats a minute, changing")
                }
            }
        }
    }

    /// The notes as a piano roll: time across, pitch up; bars faint, each
    /// octave's C fainter still.
    fn roll(&self) -> Option<(Vec<u8>, u32, u32)> {
        let tuned: Vec<&Note> = self.notes.iter().filter(|n| n.channel != 9).collect();
        if self.notes.is_empty() {
            return None;
        }
        let (lo, hi) = if tuned.is_empty() {
            (35, 81)
        } else {
            let lo = tuned.iter().map(|n| n.key).min()?;
            let hi = tuned.iter().map(|n| n.key).max()?;
            (lo.saturating_sub(2), hi.saturating_add(2).min(127))
        };
        let rows = f32::from(hi - lo + 1);
        let drums = self.notes.len() > tuned.len();
        let drum_band = if drums { 36.0 } else { 0.0 };
        let row_h = (300.0 / rows).clamp(2.0, 8.0);
        let height = (rows * row_h + drum_band + 8.0).round() as u32;
        let mut c = Canvas::new(WIDTH, height, GROUND);
        let total = self.seconds(self.end).max(0.001);
        let x = |tick: u64| (self.seconds(tick) / total) as f32 * (WIDTH as f32 - 8.0) + 4.0;
        let y = |key: u8| 4.0 + (f32::from(hi) - f32::from(key)) * row_h;
        // Each octave's C, then each bar.
        for k in lo..=hi {
            if k % 12 == 0 {
                c.rect(
                    0.0,
                    y(k) + row_h - 1.0,
                    WIDTH as f32,
                    y(k) + row_h,
                    LINE,
                    0.7,
                );
            }
        }
        if !self.smpte {
            let mut bars = Vec::new();
            let mut metres = self.metres.clone();
            if metres.first().is_none_or(|m| m.0 > 0) {
                metres.insert(0, (0, 4, 4));
            }
            for (i, &(at, n, d)) in metres.iter().enumerate() {
                let until = metres.get(i + 1).map_or(self.end, |m| m.0);
                let bar = u64::from(self.division) * 4 * u64::from(n) / u64::from(d.max(1));
                let mut t = at;
                while bar > 0 && t < until && bars.len() < 400 {
                    bars.push(t);
                    t += bar;
                }
            }
            if bars.len() < 400 {
                for t in bars {
                    let px = x(t);
                    c.rect(px, 0.0, px + 1.0, height as f32, LINE, 0.8);
                }
            }
        }
        for n in &self.notes {
            let colour = COLOURS[usize::from(n.channel) % COLOURS.len()];
            let a = 0.45 + 0.55 * f32::from(n.velocity) / 127.0;
            let (x0, x1) = (x(n.start), x(n.end).max(x(n.start) + 1.5));
            if n.channel == 9 {
                let top = height as f32 - drum_band - 2.0 + f32::from(n.key % 8) * 4.0;
                c.rect(x0, top, x0 + 1.5, top + 4.0, [0x6d, 0x6b, 0x61], a);
            } else {
                c.rect(x0, y(n.key), x1, y(n.key) + row_h.max(2.0) - 0.5, colour, a);
            }
        }
        Some((c.png().ok()?, WIDTH, height))
    }
}

fn key_name(sf: i8, minor: bool) -> String {
    const MAJOR: [&str; 15] = [
        "C♭", "G♭", "D♭", "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B", "F♯", "C♯",
    ];
    const MINOR: [&str; 15] = [
        "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B", "F♯", "C♯", "G♯", "D♯", "A♯",
    ];
    let i = (i32::from(sf) + 7).clamp(0, 14) as usize;
    if minor {
        format!("{} minor", MINOR[i])
    } else {
        format!("{} major", MAJOR[i])
    }
}

fn vlq(b: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, &x) in b.iter().enumerate().take(4) {
        v = (v << 7) | u64::from(x & 0x7f);
        if x & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// General MIDI's instruments, by program.
const GM: [&str; 128] = [
    "Acoustic Grand Piano",
    "Bright Acoustic Piano",
    "Electric Grand Piano",
    "Honky-tonk Piano",
    "Electric Piano 1",
    "Electric Piano 2",
    "Harpsichord",
    "Clavinet",
    "Celesta",
    "Glockenspiel",
    "Music Box",
    "Vibraphone",
    "Marimba",
    "Xylophone",
    "Tubular Bells",
    "Dulcimer",
    "Drawbar Organ",
    "Percussive Organ",
    "Rock Organ",
    "Church Organ",
    "Reed Organ",
    "Accordion",
    "Harmonica",
    "Tango Accordion",
    "Acoustic Guitar (nylon)",
    "Acoustic Guitar (steel)",
    "Electric Guitar (jazz)",
    "Electric Guitar (clean)",
    "Electric Guitar (muted)",
    "Overdriven Guitar",
    "Distortion Guitar",
    "Guitar Harmonics",
    "Acoustic Bass",
    "Electric Bass (finger)",
    "Electric Bass (pick)",
    "Fretless Bass",
    "Slap Bass 1",
    "Slap Bass 2",
    "Synth Bass 1",
    "Synth Bass 2",
    "Violin",
    "Viola",
    "Cello",
    "Contrabass",
    "Tremolo Strings",
    "Pizzicato Strings",
    "Orchestral Harp",
    "Timpani",
    "String Ensemble 1",
    "String Ensemble 2",
    "Synth Strings 1",
    "Synth Strings 2",
    "Choir Aahs",
    "Voice Oohs",
    "Synth Voice",
    "Orchestra Hit",
    "Trumpet",
    "Trombone",
    "Tuba",
    "Muted Trumpet",
    "French Horn",
    "Brass Section",
    "Synth Brass 1",
    "Synth Brass 2",
    "Soprano Sax",
    "Alto Sax",
    "Tenor Sax",
    "Baritone Sax",
    "Oboe",
    "English Horn",
    "Bassoon",
    "Clarinet",
    "Piccolo",
    "Flute",
    "Recorder",
    "Pan Flute",
    "Blown Bottle",
    "Shakuhachi",
    "Whistle",
    "Ocarina",
    "Lead 1 (square)",
    "Lead 2 (sawtooth)",
    "Lead 3 (calliope)",
    "Lead 4 (chiff)",
    "Lead 5 (charang)",
    "Lead 6 (voice)",
    "Lead 7 (fifths)",
    "Lead 8 (bass + lead)",
    "Pad 1 (new age)",
    "Pad 2 (warm)",
    "Pad 3 (polysynth)",
    "Pad 4 (choir)",
    "Pad 5 (bowed)",
    "Pad 6 (metallic)",
    "Pad 7 (halo)",
    "Pad 8 (sweep)",
    "FX 1 (rain)",
    "FX 2 (soundtrack)",
    "FX 3 (crystal)",
    "FX 4 (atmosphere)",
    "FX 5 (brightness)",
    "FX 6 (goblins)",
    "FX 7 (echoes)",
    "FX 8 (sci-fi)",
    "Sitar",
    "Banjo",
    "Shamisen",
    "Koto",
    "Kalimba",
    "Bagpipe",
    "Fiddle",
    "Shanai",
    "Tinkle Bell",
    "Agogo",
    "Steel Drums",
    "Woodblock",
    "Taiko Drum",
    "Melodic Tom",
    "Synth Drum",
    "Reverse Cymbal",
    "Guitar Fret Noise",
    "Breath Noise",
    "Seashore",
    "Bird Tweet",
    "Telephone Ring",
    "Helicopter",
    "Applause",
    "Gunshot",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A song of one track: 96 ticks a quarter, 100 bpm, 3/4, D major,
    /// a violin's three notes and a drum hit.
    fn song() -> Vec<u8> {
        let mut t: Vec<u8> = Vec::new();
        t.extend([0x00, 0xff, 0x03, 0x05]);
        t.extend(b"Tune1");
        t.extend([0x00, 0xff, 0x51, 0x03, 0x09, 0x27, 0xc0]);
        t.extend([0x00, 0xff, 0x58, 0x04, 0x03, 0x02, 0x18, 0x08]);
        t.extend([0x00, 0xff, 0x59, 0x02, 0x02, 0x00]);
        t.extend([0x00, 0xc0, 40]);
        for key in [62u8, 66, 69] {
            t.extend([0x00, 0x90, key, 100]);
            // Running status: the note off as a note on of zero.
            t.extend([0x60, key, 0]);
        }
        t.extend([0x00, 0x99, 36, 90, 0x10, 0x89, 36, 0]);
        t.extend([0x00, 0xff, 0x05, 0x04]);
        t.extend(b"la\rl");
        t.extend([0x00, 0xff, 0x2f, 0x00]);
        let mut b = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        b.extend((t.len() as u32).to_be_bytes());
        b.extend(t);
        b
    }

    #[test]
    fn a_song_is_its_roll_its_length_and_its_instruments() {
        let flow = flow(&song()).unwrap();
        let t = flow.text();
        assert!(t.contains("Tune1"), "{t}");
        assert!(t.contains("4 notes"), "{t}");
        assert!(t.contains("100 beats a minute"), "{t}");
        assert!(t.contains("3/4"), "{t}");
        assert!(t.contains("D major"), "{t}");
        assert!(t.contains("Violin, Drums"), "{t}");
        // Three quarters at 100 bpm, and the drum's sixteen ticks.
        assert!(t.contains("2 s"), "{t}");
        assert!(t.contains("la"), "{t}");
        assert!(
            flow.blocks
                .iter()
                .any(|b| matches!(b, scour_flow::Block::Picture(_)))
        );
    }

    #[test]
    fn what_is_no_song_is_refused() {
        assert!(flow(b"RIFF....WAVEfmt ").is_err());
        assert!(flow(b"MThd\0\0\0\x06\0\0\0\x00\0\0").is_err());
    }
}
