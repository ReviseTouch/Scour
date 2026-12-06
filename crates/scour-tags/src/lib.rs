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
//! | WAV, Wave64 | its format, its data's size, an INFO list, an ID3 tag |
//! | AIFF, AIFF-C | the common chunk's frames and rate; name, author, annotation, ID3 |
//! | WMA, WMV, ASF | the header: length less preroll, streams, content descriptions, `WM/` items, the cover |
//! | AVI | the header list's streams, their codecs and picture; an INFO list |
//! | FLV | `onMetaData`, else the first tags' codecs and the last tag's time |
//! | MPEG-TS, M2TS | the program tables' streams and languages; first and last clock |
//! | MPEG-PS, VOB, bare MPEG video | the first packets' streams, the sequence header's size; first and last packet's time |
//! | Monkey's Audio, WavPack, TTA, Musepack | each one's header; the APE tag, which an MP3 may carry too |
//! | AMR, AMR-WB | its frames, counted |
//! | AU, CAF, VOC | the header's rate and coding; CAF's packet table and information chunk |
//! | DSF, DSDIFF | the sample count or the DST frames; an ID3 tag, the edited master's title |
//! | RealMedia, RealAudio | the properties' length, the content's title, each stream's codec |
//! | AC-3, E-AC-3 | the first frame's rate, and the size over it |
//! | DV | frames of a fixed size, PAL's or NTSC's, counted by the file's |
//!
//! Which of these a file is comes from its first bytes, never its name
//! ([`media_of`]): `.ts` is TypeScript more often than a broadcast.
//!
//! A film's subtitles are read apart ([`subtitles`]): where its cues say each
//! line lies, a few thousand small reads side by side.
//!
//! Text a tag calls Latin-1 is read as UTF-8 when it is that, and as
//! Windows-1254 otherwise: that is how the programs that wrote it wrote it.

mod ac3;
mod aiff;
mod amr;
mod ape;
mod asf;
mod au;
mod avi;
mod bytes;
mod caf;
mod dsd;
mod dv;
mod ebml;
mod flac;
mod flv;
mod id3;
mod info;
mod lang;
mod mkv;
mod mp4;
mod mpeg;
mod ogg;
mod ps;
mod read;
mod rm;
mod scatter;
mod sniff;
mod subs;
mod text;
mod ts;
mod voc;
mod vorbis;
mod w64;
mod wav;

pub use info::{Info, Kind, Picture, Stream};
pub use read::{read, read_from};
pub use sniff::{HEAD, media_of, sniff};
pub use subs::{Line, subtitles, subtitles_of};
