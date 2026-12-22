//! What is read: the tags, the length, the streams, the cover.

use std::time::Duration;

/// What a sound or video file says about itself. Every field is what the file
/// holds; none is guessed from its name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub title: Option<String>,
    /// The track's artist; the album's when the track names none.
    pub artist: Option<String>,
    pub album: Option<String>,
    /// As written: `2015`, `2015-11-20`.
    pub year: Option<String>,
    /// As written: `10`, `10/12`.
    pub track: Option<String>,
    pub genre: Option<String>,
    pub comment: Option<String>,
    pub lyrics: Option<String>,
    pub duration: Option<Duration>,
    /// In the file's order.
    pub streams: Vec<Stream>,
    /// The front cover, or the first picture when none is marked so.
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Subtitle,
}

/// One stream of a file: its picture, a sound, or a subtitle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub kind: Kind,
    /// As people call it — `H.264`, `AAC`, `SRT` — or the file's own name for it.
    pub codec: String,
    /// ISO 639-1 where there is one (`tr`), else the file's code; `None` when undetermined.
    pub language: Option<String>,
    /// A video's picture, in pixels.
    pub size: Option<(u32, u32)>,
}

/// A picture the file carries, undecoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// From its first bytes where they say: `image/jpeg`, `image/png`.
    pub mime: String,
    pub data: Vec<u8>,
}

impl Info {
    /// Nothing was found in it.
    pub fn is_empty(&self) -> bool {
        *self == Info::default()
    }

    /// The words a search reads in it, one field a line: title, artist,
    /// album, genre, comment, lyrics.
    pub fn words(&self) -> String {
        [
            &self.title,
            &self.artist,
            &self.album,
            &self.genre,
            &self.comment,
            &self.lyrics,
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
    }

    /// The first stream of a kind.
    pub fn first(&self, kind: Kind) -> Option<&Stream> {
        self.streams.iter().find(|s| s.kind == kind)
    }

    /// The languages of a kind's streams, each once, in order; undetermined ones left out.
    pub fn languages(&self, kind: Kind) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for s in self.streams.iter().filter(|s| s.kind == kind) {
            if let Some(l) = s.language.as_deref()
                && !out.contains(&l)
            {
                out.push(l);
            }
        }
        out
    }
}

/// What the readers fill, and what is settled once they are done.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub info: Info,
    pub album_artist: Option<String>,
    /// With their ID3/FLAC picture type: 3 is the front cover.
    pub pictures: Vec<(u32, Picture)>,
}

impl Found {
    pub fn finish(mut self) -> Info {
        if self.info.artist.is_none() {
            self.info.artist = self.album_artist.take();
        }
        // iTunes writes a year of 0 for none.
        if self
            .info
            .year
            .as_deref()
            .is_some_and(|y| y.bytes().all(|b| b == b'0'))
        {
            self.info.year = None;
        }
        let front = self.pictures.iter().position(|(t, _)| *t == 3).unwrap_or(0);
        if front < self.pictures.len() {
            self.info.picture = Some(self.pictures.swap_remove(front).1);
        }
        self.info
    }

    pub fn stream(&mut self, kind: Kind, codec: &str) {
        self.info.streams.push(Stream {
            kind,
            codec: codec.to_owned(),
            language: None,
            size: None,
        });
    }
}

/// Fills an empty field with a value that says something, mended.
pub(crate) fn put(slot: &mut Option<String>, value: &str) {
    let v = value.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if slot.is_none() && !v.is_empty() {
        *slot = Some(crate::text::mend(v).into_owned());
    }
}

/// A picture's media type, by its first bytes; `claimed` when they say nothing.
pub(crate) fn picture(data: Vec<u8>, claimed: &str) -> Picture {
    let mime = match data.as_slice() {
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [b'B', b'M', ..] => "image/bmp",
        _ => claimed,
    };
    Picture {
        mime: mime.to_owned(),
        data,
    }
}
