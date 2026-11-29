//! Files built here, byte by byte, as each format lays itself out.

use scour_tags::{Info, Kind, read_from};
use std::io::Cursor;
use std::time::Duration;

fn read(bytes: &[u8]) -> Info {
    read_from(Cursor::new(bytes), bytes.len() as u64).unwrap()
}

fn be32(n: usize) -> [u8; 4] {
    (n as u32).to_be_bytes()
}

fn le32(n: usize) -> [u8; 4] {
    (n as u32).to_le_bytes()
}

fn synchsafe(n: usize) -> [u8; 4] {
    [
        (n >> 21) as u8 & 0x7F,
        (n >> 14) as u8 & 0x7F,
        (n >> 7) as u8 & 0x7F,
        n as u8 & 0x7F,
    ]
}

fn id3_frame(id: &[u8], body: &[u8]) -> Vec<u8> {
    [id, &be32(body.len()), &[0, 0], body].concat()
}

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];

/// An MPEG-1 layer III frame at 128 kbit/s, 44.1 kHz, stereo, its Xing header counting `frames`.
fn mp3_frame(frames: usize) -> Vec<u8> {
    let mut f = vec![0u8; 417];
    f[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    f[36..40].copy_from_slice(b"Xing");
    f[40..44].copy_from_slice(&be32(1));
    f[44..48].copy_from_slice(&be32(frames));
    f
}

#[test]
fn an_mp3_gives_its_tags_its_cover_and_its_counted_length() {
    let utf16: Vec<u8> = [
        &[1u8, 0xFF, 0xFE][..],
        &"Sezen Aksu"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    ]
    .concat();
    let frames = [
        id3_frame(b"TIT2", b"\x00Gidemem \xDEark\xFDs\xFD"),
        id3_frame(b"TPE1", &utf16),
        id3_frame(b"TCON", b"\x00(13)"),
        id3_frame(
            b"APIC",
            &[&[0u8][..], b"image/jpeg\0", &[3], b"\0", JPEG].concat(),
        ),
    ]
    .concat();
    let mut file = [&b"ID3\x03\x00\x00"[..], &synchsafe(frames.len()), &frames].concat();
    file.extend(mp3_frame(1000));
    file.extend(mp3_frame(0));
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Gidemem Şarkısı"));
    assert_eq!(info.artist.as_deref(), Some("Sezen Aksu"));
    assert_eq!(info.genre.as_deref(), Some("Pop"));
    assert_eq!(
        info.picture.as_ref().map(|p| p.mime.as_str()),
        Some("image/jpeg")
    );
    assert_eq!(
        info.first(Kind::Audio).map(|s| s.codec.as_str()),
        Some("MP3")
    );
    let secs = info.duration.unwrap().as_secs_f64();
    assert!((secs - 1000.0 * 1152.0 / 44_100.0).abs() < 0.01, "{secs}");
}

#[test]
fn id3_version_1_fills_what_version_2_left() {
    let mut file = mp3_frame(10);
    let mut v1 = vec![0u8; 128];
    v1[..3].copy_from_slice(b"TAG");
    v1[3..9].copy_from_slice(b"Ba\xFEl\xFDk");
    v1[33..38].copy_from_slice(b"Kimse");
    v1[127] = 17;
    file.extend(v1);
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Başlık"));
    assert_eq!(info.artist.as_deref(), Some("Kimse"));
    assert_eq!(info.genre.as_deref(), Some("Rock"));
}

fn flac_block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
    let n = body.len();
    [
        &[
            kind | if last { 0x80 } else { 0 },
            (n >> 16) as u8,
            (n >> 8) as u8,
            n as u8,
        ][..],
        body,
    ]
    .concat()
}

fn vorbis_comments(entries: &[&str]) -> Vec<u8> {
    let mut b = [&le32(3)[..], b"lib", &le32(entries.len())].concat();
    for e in entries {
        b.extend(le32(e.len()));
        b.extend(e.as_bytes());
    }
    b
}

#[test]
fn a_flac_gives_its_comments_its_picture_and_its_length() {
    let mut info = vec![0u8; 34];
    // 44100 Hz in 20 bits, then 441000 samples in 36.
    info[10..13].copy_from_slice(&[0x0A, 0xC4, 0x40]);
    info[14..18].copy_from_slice(&be32(441_000));
    let picture = [
        &be32(3)[..],
        &be32(9),
        b"image/png",
        &be32(0),
        &[0; 16],
        &be32(JPEG.len()),
        JPEG,
    ]
    .concat();
    let file = [
        &b"fLaC"[..],
        &flac_block(0, false, &info),
        &flac_block(
            4,
            false,
            &vorbis_comments(&["TITLE=Gece", "ALBUMARTIST=Grup", "LYRICS=söz"]),
        ),
        &flac_block(6, true, &picture),
    ]
    .concat();
    let got = read(&file);
    assert_eq!(got.title.as_deref(), Some("Gece"));
    assert_eq!(
        got.artist.as_deref(),
        Some("Grup"),
        "the album's artist when the track names none"
    );
    assert_eq!(got.duration, Some(Duration::from_secs(10)));
    assert_eq!(
        got.picture.unwrap().mime,
        "image/jpeg",
        "by its bytes, not its claim"
    );
    assert!(read(&file).words().contains("söz"));
}

fn mp4_box(kind: &[u8], body: &[u8]) -> Vec<u8> {
    [&be32(body.len() + 8)[..], kind, body].concat()
}

#[test]
fn an_mp4_gives_its_tracks_wherever_its_moov_lies() {
    let mut tkhd = vec![0u8; 84];
    tkhd[76..80].copy_from_slice(&be32(1920 << 16));
    tkhd[80..84].copy_from_slice(&be32(1080 << 16));
    let mut mdhd = vec![0u8; 24];
    // "tur": t=20, u=21, r=18, five bits each.
    mdhd[20..22].copy_from_slice(&((20u16 << 10) | (21 << 5) | 18).to_be_bytes());
    let stsd = [&[0u8; 4][..], &be32(1), &mp4_box(b"avc1", &[0; 8])].concat();
    let minf = mp4_box(b"minf", &mp4_box(b"stbl", &mp4_box(b"stsd", &stsd)));
    let mdia = mp4_box(
        b"mdia",
        &[
            mp4_box(b"mdhd", &mdhd),
            mp4_box(b"hdlr", &[&[0u8; 8][..], b"vide"].concat()),
            minf,
        ]
        .concat(),
    );
    let trak = mp4_box(b"trak", &[mp4_box(b"tkhd", &tkhd), mdia].concat());
    let mut mvhd = vec![0u8; 20];
    mvhd[12..16].copy_from_slice(&be32(1000));
    mvhd[16..20].copy_from_slice(&be32(5000));
    let data = [&be32(1)[..], &[0; 4], b"Film"].concat();
    let ilst = mp4_box(b"ilst", &mp4_box(b"\xA9nam", &mp4_box(b"data", &data)));
    let meta = mp4_box(
        b"meta",
        &[&[0u8; 4][..], &mp4_box(b"hdlr", &[0; 25]), &ilst].concat(),
    );
    let moov = mp4_box(
        b"moov",
        &[mp4_box(b"mvhd", &mvhd), trak, mp4_box(b"udta", &meta)].concat(),
    );
    let file = [
        mp4_box(b"ftyp", b"isom"),
        mp4_box(b"mdat", &[0; 4096]),
        moov,
    ]
    .concat();
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Film"));
    assert_eq!(info.duration, Some(Duration::from_secs(5)));
    let video = info.first(Kind::Video).unwrap();
    assert_eq!(
        (video.codec.as_str(), video.size),
        ("H.264", Some((1920, 1080)))
    );
    assert_eq!(video.language.as_deref(), Some("tr"));
}

fn ebml(id: &[u8], body: &[u8]) -> Vec<u8> {
    let n = body.len();
    assert!(n < 0x3FFF);
    [id, &[0x40 | (n >> 8) as u8, n as u8], body].concat()
}

fn track(kind: u8, codec: &str, extra: &[u8]) -> Vec<u8> {
    ebml(
        &[0xAE],
        &[
            ebml(&[0x83], &[kind]),
            ebml(&[0x86], codec.as_bytes()),
            extra.to_vec(),
        ]
        .concat(),
    )
}

#[test]
fn a_matroska_file_gives_its_streams_and_their_languages() {
    let info = ebml(
        &[0x15, 0x49, 0xA9, 0x66],
        &[
            ebml(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
            ebml(&[0x44, 0x89], &90_000.0f64.to_be_bytes()),
        ]
        .concat(),
    );
    let size = ebml(
        &[0xE0],
        &[ebml(&[0xB0], &[0x07, 0x80]), ebml(&[0xBA], &[0x04, 0x38])].concat(),
    );
    let tracks = ebml(
        &[0x16, 0x54, 0xAE, 0x6B],
        &[
            track(1, "V_MPEGH/ISO/HEVC", &size),
            track(2, "A_EAC3", &ebml(&[0x22, 0xB5, 0x9C], b"cze")),
            track(0x11, "S_TEXT/UTF8", &ebml(&[0x22, 0xB5, 0x9C], b"tur")),
            track(0x11, "S_HDMV/PGS", &ebml(&[0x22, 0xB5, 0x9C], b"und")),
        ]
        .concat(),
    );
    let cluster = [
        &[
            0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ][..],
        &[0; 64],
    ]
    .concat();
    // A segment of unknown size, as a recorder writes it.
    let segment = [
        &[
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ][..],
        &info,
        &tracks,
        &cluster,
    ]
    .concat();
    let file = [
        ebml(&[0x1A, 0x45, 0xDF, 0xA3], &ebml(&[0x42, 0x82], b"matroska")),
        segment,
    ]
    .concat();
    let got = read(&file);
    assert_eq!(got.duration, Some(Duration::from_secs(90)));
    assert_eq!(
        got.first(Kind::Video).map(|v| (v.codec.as_str(), v.size)),
        Some(("H.265", Some((1920, 1080))))
    );
    assert_eq!(got.languages(Kind::Audio), ["cs"]);
    assert_eq!(
        got.languages(Kind::Subtitle),
        ["tr"],
        "the undetermined one left out"
    );
}

fn ogg_page(serial: u32, granule: u64, packet: &[u8]) -> Vec<u8> {
    let mut segments: Vec<u8> = vec![255; packet.len() / 255];
    segments.push((packet.len() % 255) as u8);
    let mut h = b"OggS\x00\x00".to_vec();
    h.extend(granule.to_le_bytes());
    h.extend(serial.to_le_bytes());
    h.extend([0; 8]);
    h.push(segments.len() as u8);
    [h, segments, packet.to_vec()].concat()
}

#[test]
fn an_opus_file_gives_its_tags_and_its_length_less_the_skip() {
    let head = [
        &b"OpusHead\x01\x02"[..],
        &312u16.to_le_bytes(),
        &48_000u32.to_le_bytes(),
        &[0, 0, 0],
    ]
    .concat();
    let tags = [
        &b"OpusTags"[..],
        &vorbis_comments(&["ARTIST=Biri", "TITLE=Ses"]),
    ]
    .concat();
    let file = [
        ogg_page(7, 0, &head),
        ogg_page(7, 0, &tags),
        ogg_page(7, 3 * 48_000 + 312, &[0; 10]),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(
        (info.title.as_deref(), info.artist.as_deref()),
        (Some("Ses"), Some("Biri"))
    );
    assert_eq!(info.duration, Some(Duration::from_secs(3)));
    assert_eq!(info.first(Kind::Audio).unwrap().codec, "Opus");
}

#[test]
fn a_wav_gives_its_info_list_and_its_length() {
    let fmt = [
        &1u16.to_le_bytes()[..],
        &2u16.to_le_bytes(),
        &le32(44_100),
        &le32(176_400),
        &[4, 0, 16, 0],
    ]
    .concat();
    let list = [&b"INFO"[..], b"INAM", &le32(4), b"Kay\xFD"].concat();
    let body = [
        &b"WAVE"[..],
        b"fmt ",
        &le32(fmt.len()),
        &fmt,
        b"LIST",
        &le32(list.len()),
        &list,
        b"data",
        &le32(352_800),
    ]
    .concat();
    let file = [&b"RIFF"[..], &le32(body.len()), &body].concat();
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Kayı"));
    assert_eq!(info.duration, Some(Duration::from_secs(2)));
}

#[test]
fn a_file_of_no_kind_read_here_says_nothing() {
    assert!(read(b"%PDF-1.7\n").is_empty());
    assert!(read(b"").is_empty());
}

/// An unsigned integer element of four bytes, whatever its value.
fn ebml_u32(id: &[u8], n: usize) -> Vec<u8> {
    ebml(id, &(n as u32).to_be_bytes())
}

#[test]
fn a_films_subtitles_are_read_where_its_cues_say() {
    let info = ebml(
        &[0x15, 0x49, 0xA9, 0x66],
        &ebml(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
    );
    let sub = |n: u8, codec: &str, lang: &[u8]| {
        ebml(
            &[0xAE],
            &[
                ebml(&[0xD7], &[n]),
                ebml(&[0x83], &[0x11]),
                ebml(&[0x86], codec.as_bytes()),
                ebml(&[0x22, 0xB5, 0x9C], lang),
            ]
            .concat(),
        )
    };
    let tracks = ebml(
        &[0x16, 0x54, 0xAE, 0x6B],
        &[sub(2, "S_TEXT/UTF8", b"tur"), sub(3, "S_TEXT/ASS", b"eng")].concat(),
    );
    let block =
        |track: u8, text: &[u8]| ebml(&[0xA3], &[&[0x80 | track, 0, 0, 0x80][..], text].concat());
    let timecode = ebml(&[0xE7], &[0]);
    let first = block(2, b"Merhaba <i>d\xC3\xBCnya</i>");
    let second = block(3, b"5,0,Default,,0,0,0,,{\\i1}Hello\\Nworld");
    let cluster_body = [timecode.clone(), first.clone(), second].concat();
    let point = |time: usize, track: usize, cluster: usize, at: usize| {
        let place = [
            ebml_u32(&[0xF7], track),
            ebml_u32(&[0xF1], cluster),
            ebml_u32(&[0xF0], at),
        ]
        .concat();
        ebml(
            &[0xBB],
            &[ebml_u32(&[0xB3], time), ebml(&[0xB7], &place)].concat(),
        )
    };
    // The cues' length does not hang on their values: four bytes each.
    let cues_len = ebml(
        &[0x1C, 0x53, 0xBB, 0x6B],
        &[point(0, 0, 0, 0), point(0, 0, 0, 0)].concat(),
    )
    .len();
    let cluster_at = info.len() + tracks.len() + cues_len;
    let cues = ebml(
        &[0x1C, 0x53, 0xBB, 0x6B],
        &[
            point(1500, 2, cluster_at, timecode.len()),
            point(2000, 3, cluster_at, timecode.len() + first.len()),
        ]
        .concat(),
    );
    let cluster = ebml(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);
    let segment = [
        &[
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ][..],
        &info,
        &tracks,
        &cues,
        &cluster,
    ]
    .concat();
    let film = [
        ebml(&[0x1A, 0x45, 0xDF, 0xA3], &ebml(&[0x42, 0x82], b"matroska")),
        segment,
    ]
    .concat();
    let path = std::env::temp_dir().join(format!("scour-tags-subs-{}.mkv", std::process::id()));
    std::fs::write(&path, &film).unwrap();
    let lines = scour_tags::subtitles(&path);
    std::fs::remove_file(&path).unwrap();
    let lines = lines.unwrap();
    let said: Vec<(&str, Option<&str>, u64)> = lines
        .iter()
        .map(|l| {
            (
                l.text.as_str(),
                l.language.as_deref(),
                l.at.as_millis() as u64,
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("Merhaba dünya", Some("tr"), 1500),
            ("Hello world", Some("en"), 2000)
        ]
    );
    assert_eq!((lines[0].stream, lines[1].stream), (0, 1));
}
