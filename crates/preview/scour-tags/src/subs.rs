//! A film's subtitles, read where its cues say each line lies. A Matroska
//! muxer indexes every subtitle block — its time, its cluster, its place in
//! the cluster — so the lines of a two-hour film are a few thousand small
//! reads (`scatter`), a few megabytes, and not the film's gigabytes.

use crate::ebml::{self, CUES, INFO, TRACKS, elements, string, uint};
use crate::read::Src;
use crate::{lang, scatter};
use std::fs::File;
use std::io;
use std::path::Path;
use std::time::Duration;

/// Read at each line's place; a longer block is read again whole.
const BLOCK_READ: usize = 1024;
const MAX_BLOCK: u64 = 64 << 10;
const MAX_LINES: usize = 200_000;

/// One subtitle line, and when it is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Which subtitle stream, counted from 0 among the file's subtitles.
    pub stream: usize,
    /// ISO 639-1 where there is one; `None` when undetermined.
    pub language: Option<String>,
    pub at: Duration,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    Plain,
    Ass,
}

struct Track {
    number: u64,
    stream: usize,
    language: Option<String>,
    text: Text,
    /// Header stripping: bytes the muxer took off the front of every block.
    stripped: Vec<u8>,
}

/// What the file's text subtitles say, line by line, in the order said.
/// Matroska and WebM only, and only the lines its cues point to; picture
/// subtitles, compressed tracks and other files give none.
pub fn subtitles(path: &Path) -> io::Result<Vec<Line>> {
    subtitles_of(&File::open(path)?)
}

/// The same, of a file the caller opened as it wanted.
pub fn subtitles_of(file: &File) -> io::Result<Vec<Line>> {
    let len = file.metadata()?.len();
    let mut src = Src::new(file, len);
    let Some(segment) = ebml::segment(&mut src, &[INFO, TRACKS, CUES])? else {
        return Ok(Vec::new());
    };
    let part = |id| {
        segment
            .parts
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, b)| b.as_slice())
    };
    let tracks = part(TRACKS).map(text_tracks).unwrap_or_default();
    let scale = part(INFO).and_then(timescale).unwrap_or(1_000_000);
    let cues = match part(CUES) {
        Some(c) if !tracks.is_empty() => cue_points(c, &tracks),
        _ => return Ok(Vec::new()),
    };
    let read = Reading {
        file,
        cues: &cues,
        tracks: &tracks,
        scale,
    };
    let mut lines = Vec::with_capacity(cues.len());
    let all: Vec<usize> = (0..cues.len()).collect();
    // A muxer writes every cluster's size in as many bytes: a few clusters
    // say how many, and a block that does not parse so is read again by its
    // own cluster's header.
    let left = match shared_header(file, segment.start, &cues)? {
        Some(head) => read.lines(&all, |c| Some(segment.start + c + head), &mut lines)?,
        None => all,
    };
    if !left.is_empty() {
        let bodies = cluster_bodies(file, segment.start, &cues, &left)?;
        let body = |c: u64| {
            let i = bodies.binary_search_by_key(&c, |b| b.0).ok()?;
            Some(bodies[i].1)
        };
        read.lines(&left, body, &mut lines)?;
    }
    lines.sort_by(|a, b| a.at.cmp(&b.at).then(a.stream.cmp(&b.stream)));
    Ok(lines)
}

/// The header length of a cluster, from its first bytes.
fn header_len(h: &[u8]) -> Option<u64> {
    let (_, il) = ebml::id(h)?;
    let (_, sl) = ebml::size(h.get(il..)?)?;
    Some((il + sl) as u64)
}

/// The header length the first, middle and last cluster share, if they do.
fn shared_header(file: &File, start: u64, cues: &[Cue]) -> io::Result<Option<u64>> {
    let (Some(first), Some(last)) = (cues.first(), cues.last()) else {
        return Ok(None);
    };
    let middle = &cues[cues.len() / 2];
    let places = [first, middle, last].map(|c| (start + c.cluster, 12));
    let lens: Vec<Option<u64>> = scatter::read_all(file, &places)?
        .iter()
        .map(|h| header_len(h))
        .collect();
    Ok(lens[0].filter(|_| lens.iter().all(|l| *l == lens[0])))
}

/// Where each cluster of the cues `which` has its body, read from its header.
fn cluster_bodies(
    file: &File,
    start: u64,
    cues: &[Cue],
    which: &[usize],
) -> io::Result<Vec<(u64, u64)>> {
    let mut clusters: Vec<u64> = which.iter().map(|&k| cues[k].cluster).collect();
    clusters.sort_unstable();
    clusters.dedup();
    let places: Vec<u64> = clusters.iter().map(|c| start + c).collect();
    let heads = scatter::Spans::read(file, &places, 12)?;
    Ok(clusters
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| Some((c, start + c + header_len(heads.at(i))?)))
        .collect())
}

struct Reading<'a> {
    file: &'a File,
    cues: &'a [Cue],
    tracks: &'a [Track],
    scale: u64,
}

impl Reading<'_> {
    /// The lines of the cues `which`, their clusters' bodies where `body`
    /// says; the cues whose place held no block of their track are returned.
    fn lines(
        &self,
        which: &[usize],
        body: impl Fn(u64) -> Option<u64>,
        lines: &mut Vec<Line>,
    ) -> io::Result<Vec<usize>> {
        let at: Vec<(usize, u64)> = which
            .iter()
            .filter_map(|&k| Some((k, body(self.cues[k].cluster)? + self.cues[k].relative)))
            .collect();
        let places: Vec<u64> = at.iter().map(|a| a.1).collect();
        let blocks = scatter::Spans::read(self.file, &places, BLOCK_READ)?;
        let mut missed = Vec::new();
        for (j, &(k, place)) in at.iter().enumerate() {
            let (cue, block) = (&self.cues[k], blocks.at(j));
            let track = &self.tracks[cue.track];
            let whole = match block_len(block) {
                Some(n) if n > block.len() as u64 && n <= MAX_BLOCK => {
                    scatter::read_all(self.file, &[(place, n as usize)])?.remove(0)
                }
                _ => block.to_vec(),
            };
            let Some(data) = block_data(&whole, track.number) else {
                missed.push(k);
                continue;
            };
            let raw = [track.stripped.as_slice(), data].concat();
            let text = words(&String::from_utf8_lossy(&raw), track.text);
            if !text.is_empty() {
                lines.push(Line {
                    stream: track.stream,
                    language: track.language.clone(),
                    at: Duration::from_nanos(cue.time.saturating_mul(self.scale)),
                    text,
                });
            }
        }
        Ok(missed)
    }
}

/// The text subtitle tracks, each with its place among the file's subtitles.
fn text_tracks(b: &[u8]) -> Vec<Track> {
    let mut out = Vec::new();
    let mut subtitles = 0;
    for (_, entry) in elements(b).filter(|(i, _)| *i == 0xAE) {
        let (mut kind, mut number, mut codec) = (0, 0, String::new());
        let (mut language, mut bcp47, mut encodings) = (None, None, None);
        for (i, v) in elements(entry) {
            match i {
                0x83 => kind = uint(v),
                0xD7 => number = uint(v),
                0x86 => codec = string(v),
                0x22_B59C => language = Some(string(v)),
                0x22_B59D => bcp47 = Some(string(v)),
                0x6D80 => encodings = Some(v),
                _ => {}
            }
        }
        if kind != 0x11 {
            continue;
        }
        let stream = subtitles;
        subtitles += 1;
        let text = match codec.as_str() {
            "S_TEXT/UTF8" | "S_TEXT/WEBVTT" => Text::Plain,
            "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Text::Ass,
            _ => continue,
        };
        let Some(stripped) = encodings.map_or(Some(Vec::new()), stripping) else {
            continue;
        };
        out.push(Track {
            number,
            stream,
            language: lang::short(&bcp47.or(language).unwrap_or_else(|| "eng".to_owned())),
            text,
            stripped,
        });
    }
    out
}

/// What a track's encodings take off its blocks: header stripping is undone
/// here; zlib, bzip2, LZO and encryption are not, and leave the track out.
fn stripping(encodings: &[u8]) -> Option<Vec<u8>> {
    let mut stripped = Vec::new();
    for (_, encoding) in elements(encodings).filter(|(i, _)| *i == 0x6240) {
        for (i, v) in elements(encoding) {
            match i {
                0x5035 => return None,
                0x5034 => {
                    // Algorithm 0, zlib, is what an absent one means.
                    let mut algorithm = 0;
                    for (j, w) in elements(v) {
                        match j {
                            0x4254 => algorithm = uint(w),
                            0x4255 => stripped = w.to_vec(),
                            _ => {}
                        }
                    }
                    if algorithm != 3 {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    Some(stripped)
}

fn timescale(info: &[u8]) -> Option<u64> {
    elements(info)
        .find(|(i, _)| *i == 0x2A_D7B1)
        .map(|(_, v)| uint(v))
}

struct Cue {
    track: usize,
    time: u64,
    cluster: u64,
    relative: u64,
}

/// Every cue point of a text subtitle track that says where in its cluster
/// the block lies; one that does not would need its cluster read.
fn cue_points(cues: &[u8], tracks: &[Track]) -> Vec<Cue> {
    let mut out = Vec::new();
    for (_, point) in elements(cues).filter(|(i, _)| *i == 0xBB) {
        let time = elements(point)
            .find(|(i, _)| *i == 0xB3)
            .map_or(0, |(_, v)| uint(v));
        for (_, at) in elements(point).filter(|(i, _)| *i == 0xB7) {
            let (mut number, mut cluster, mut relative) = (0, None, None);
            for (i, v) in elements(at) {
                match i {
                    0xF7 => number = uint(v),
                    0xF1 => cluster = Some(uint(v)),
                    0xF0 => relative = Some(uint(v)),
                    _ => {}
                }
            }
            if let (Some(track), Some(cluster), Some(relative)) = (
                tracks.iter().position(|t| t.number == number),
                cluster,
                relative,
            ) && out.len() < MAX_LINES
            {
                out.push(Cue {
                    track,
                    time,
                    cluster,
                    relative,
                });
            }
        }
    }
    out
}

/// How long a block element is, its header included.
fn block_len(b: &[u8]) -> Option<u64> {
    let (_, il) = ebml::id(b)?;
    let (size, sl) = ebml::size(b.get(il..)?)?;
    Some((il + sl) as u64 + size?)
}

/// A SimpleBlock's or a BlockGroup's frame, past its track, time and flags;
/// `None` when it is not a block of track `track`.
fn block_data(b: &[u8], track: u64) -> Option<&[u8]> {
    let (id, il) = ebml::id(b)?;
    let (size, sl) = ebml::size(b.get(il..)?)?;
    let body = b.get(il + sl..)?;
    let body = &body[..size.map_or(body.len(), |s| (s as usize).min(body.len()))];
    let block = match id {
        0xA3 => body,
        0xA0 => elements(body).find(|(i, _)| *i == 0xA1)?.1,
        _ => return None,
    };
    let (number, tl) = ebml::size(block)?;
    (number? == track).then_some(())?;
    block.get(tl + 3..)
}

/// A line's words: ASS's fields before its text and its `{…}` overrides
/// taken off, its `\N` breaks made spaces; tags like `<i>` taken off.
fn words(raw: &str, text: Text) -> String {
    let body = match text {
        Text::Ass => raw.splitn(9, ',').nth(8).unwrap_or(""),
        Text::Plain => raw,
    };
    let mut out = String::with_capacity(body.len());
    let mut skip: Option<char> = None;
    for c in body.chars() {
        match (skip, c) {
            (Some(end), _) if c == end => skip = None,
            (Some(_), _) => {}
            (None, '{') if text == Text::Ass => skip = Some('}'),
            (None, '<') => skip = Some('>'),
            _ => out.push(c),
        }
    }
    out.replace("\\N", " ")
        .replace("\\n", " ")
        .replace("\\h", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{Text, words};

    #[test]
    fn a_line_is_its_words() {
        assert_eq!(
            words("<i>Kimse yok mu?</i>\nYok.", Text::Plain),
            "Kimse yok mu? Yok."
        );
        assert_eq!(
            words("3,0,Default,,0,0,0,,{\\an8}Bir, iki\\Nüç", Text::Ass),
            "Bir, iki üç"
        );
    }
}
