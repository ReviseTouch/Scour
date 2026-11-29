//! What a sound or video file says about itself, read from its container:
//! title, artist, album, year, lyrics, the cover, its length, and its streams
//! with their codecs, picture sizes and languages. Nothing is decoded, and a
//! file is read only where its tags and headers are — a film's clusters, an
//! MP3's frames past the first, are never touched.
//!
//! | file | read |
//! |---|---|
//! | MP3, AAC | ID3 2.2–2.4 and 1; the first frame, and its Xing or VBRI count |
//! | FLAC | stream info, Vorbis comments, pictures |
//! | Ogg Vorbis, Opus, FLAC, Speex, Theora | the first stream's headers and comments; its last page |
//! | MP4, M4A, MOV | `moov`: the length, each track, iTunes' items |
//! | Matroska, WebM | the segment's info, tracks and tags, where they are |
//! | WAV | its format, its data's size, an INFO list, an ID3 tag |
//!
//! A film's subtitles are read apart ([`subtitles`]): where its cues say each
//! line lies, a few thousand small reads side by side.
//!
//! Text a tag calls Latin-1 is read as UTF-8 when it is that, and as
//! Windows-1254 otherwise: that is how the programs that wrote it wrote it.

mod bytes;
mod ebml;
mod flac;
mod id3;
mod info;
mod lang;
mod mkv;
mod mp4;
mod mpeg;
mod ogg;
mod read;
mod scatter;
mod subs;
mod text;
mod vorbis;
mod wav;

pub use info::{Info, Kind, Picture, Stream};
pub use read::{read, read_from};
pub use subs::{Line, subtitles, subtitles_of};
