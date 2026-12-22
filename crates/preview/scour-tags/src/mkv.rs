//! Matroska and WebM: the segment's info, tracks and tags, wherever they
//! are (`ebml::segment`); the clusters themselves are never read.

use crate::ebml::{self, INFO, TAGS, TRACKS, elements, string, uint};
use crate::info::{Found, Kind, Stream, put};
use crate::lang;
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

#[derive(Default)]
struct Walk {
    scale: Option<u64>,
    length: Option<f64>,
}

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let Some(segment) = ebml::segment(src, &[INFO, TRACKS, TAGS])? else {
        return Ok(());
    };
    let mut walk = Walk::default();
    for (i, body) in &segment.parts {
        match *i {
            INFO => info(body, &mut walk, found),
            TRACKS => elements(body)
                .filter(|(i, _)| *i == 0xAE)
                .for_each(|(_, t)| track(t, found)),
            _ => elements(body)
                .filter(|(i, _)| *i == 0x7373)
                .for_each(|(_, t)| tag(t, found)),
        }
    }
    if let Some(length) = walk.length.filter(|l| l.is_finite() && *l > 0.0) {
        let ns = length * walk.scale.unwrap_or(1_000_000) as f64;
        found.info.duration = Duration::try_from_secs_f64(ns / 1e9).ok();
    }
    Ok(())
}

fn info(b: &[u8], walk: &mut Walk, found: &mut Found) {
    for (i, v) in elements(b) {
        match i {
            0x2A_D7B1 => walk.scale = Some(uint(v)),
            0x4489 => {
                walk.length = match v.len() {
                    4 => v.try_into().ok().map(|x| f64::from(f32::from_be_bytes(x))),
                    8 => v.try_into().ok().map(f64::from_be_bytes),
                    _ => None,
                };
            }
            0x7BA9 => put(&mut found.info.title, &string(v)),
            _ => {}
        }
    }
}

fn track(b: &[u8], found: &mut Found) {
    let (mut kind, mut codec_id, mut size) = (0, String::new(), (0, 0));
    let (mut language, mut bcp47) = (None, None);
    for (i, v) in elements(b) {
        match i {
            0x83 => kind = uint(v),
            0x86 => codec_id = string(v),
            0x22_B59C => language = Some(string(v)),
            0x22_B59D => bcp47 = Some(string(v)),
            0xE0 => {
                for (j, w) in elements(v) {
                    match j {
                        0xB0 => size.0 = uint(w) as u32,
                        0xBA => size.1 = uint(w) as u32,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let kind = match kind {
        1 => Kind::Video,
        2 => Kind::Audio,
        0x11 => Kind::Subtitle,
        _ => return,
    };
    // Matroska's default language is English: a track that names none is.
    let code = bcp47.or(language).unwrap_or_else(|| "eng".to_owned());
    found.info.streams.push(Stream {
        kind,
        codec: codec(&codec_id),
        language: lang::short(&code),
        size: (kind == Kind::Video && size.0 > 0 && size.1 > 0).then_some(size),
    });
}

/// A tag for the whole file — none that names a track, chapter or attachment.
fn tag(b: &[u8], found: &mut Found) {
    let targets_part = elements(b)
        .filter(|(i, _)| *i == 0x63C0)
        .any(|(_, t)| elements(t).any(|(i, _)| matches!(i, 0x63C4..=0x63C6)));
    if targets_part {
        return;
    }
    for (_, simple) in elements(b).filter(|(i, _)| *i == 0x67C8) {
        let (mut name, mut value) = (String::new(), String::new());
        for (i, v) in elements(simple) {
            match i {
                0x45A3 => name = string(v).to_ascii_uppercase(),
                0x4487 => value = string(v),
                _ => {}
            }
        }
        let info = &mut found.info;
        match name.as_str() {
            "TITLE" => put(&mut info.title, &value),
            "ARTIST" | "PERFORMER" => put(&mut info.artist, &value),
            "ALBUM" => put(&mut info.album, &value),
            "DATE_RELEASED" | "DATE_RECORDED" => put(&mut info.year, &value),
            "GENRE" => put(&mut info.genre, &value),
            "COMMENT" | "DESCRIPTION" => put(&mut info.comment, &value),
            _ => {}
        }
    }
}

fn codec(id: &str) -> String {
    let named = match id {
        "V_MPEG4/ISO/AVC" => "H.264",
        "V_MPEGH/ISO/HEVC" => "H.265",
        "V_AV1" => "AV1",
        "V_VP9" => "VP9",
        "V_VP8" => "VP8",
        "V_MPEG1" => "MPEG-1",
        "V_MPEG2" => "MPEG-2",
        "V_THEORA" => "Theora",
        "V_PRORES" => "ProRes",
        "V_MJPEG" => "Motion JPEG",
        "A_OPUS" => "Opus",
        "A_VORBIS" => "Vorbis",
        "A_FLAC" => "FLAC",
        "A_AC3" => "AC-3",
        "A_EAC3" => "E-AC-3",
        "A_TRUEHD" => "TrueHD",
        "A_MPEG/L3" => "MP3",
        "A_MPEG/L2" => "MP2",
        "A_ALAC" => "ALAC",
        "S_TEXT/UTF8" => "SRT",
        "S_TEXT/ASS" | "S_ASS" => "ASS",
        "S_TEXT/SSA" | "S_SSA" => "SSA",
        "S_TEXT/WEBVTT" => "WebVTT",
        "S_HDMV/PGS" => "PGS",
        "S_VOBSUB" => "VobSub",
        "S_DVBSUB" => "DVB",
        _ if id.starts_with("V_MPEG4/") => "MPEG-4",
        _ if id.starts_with("A_AAC") => "AAC",
        _ if id.starts_with("A_DTS") => "DTS",
        _ if id.starts_with("A_PCM") => "PCM",
        _ => return id.to_owned(),
    };
    named.to_owned()
}
