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

// Added 2026-12-06: the rest of what a sound or a film is kept in.

fn le16(n: usize) -> [u8; 2] {
    (n as u16).to_le_bytes()
}

fn be16(n: usize) -> [u8; 2] {
    (n as u16).to_be_bytes()
}

fn le64(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn secs(info: &Info) -> f64 {
    info.duration.expect("a length").as_secs_f64()
}

fn codecs(info: &Info) -> Vec<(Kind, &str)> {
    info.streams
        .iter()
        .map(|s| (s.kind, s.codec.as_str()))
        .collect()
}

#[test]
fn an_aiff_gives_its_name_chunk_and_its_length() {
    // 44 100 as an 80-bit extended number.
    let rate = [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0];
    let comm = [&be16(2)[..], &be32(88_200), &be16(16), &rate].concat();
    let name = "Kayıt".as_bytes();
    let body = [
        &b"AIFF"[..],
        b"COMM",
        &be32(comm.len()),
        &comm,
        b"NAME",
        &be32(name.len()),
        name,
        &[0][..name.len() % 2],
        b"SSND",
        &be32(8),
        &[0; 8],
    ]
    .concat();
    let info = read(&[&b"FORM"[..], &be32(body.len()), &body].concat());
    assert_eq!(info.title.as_deref(), Some("Kayıt"));
    assert_eq!(secs(&info), 2.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "PCM")]);
}

fn guid(s: &str) -> Vec<u8> {
    // As ASF stores one: the first three groups little-endian.
    let hex: Vec<u8> = s
        .replace('-', "")
        .as_bytes()
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    [
        hex[..4].iter().rev().copied().collect::<Vec<_>>(),
        hex[4..6].iter().rev().copied().collect(),
        hex[6..8].iter().rev().copied().collect(),
        hex[8..].to_vec(),
    ]
    .concat()
}

fn asf_object(id: &str, body: &[u8]) -> Vec<u8> {
    [&guid(id)[..], &le64(24 + body.len() as u64), body].concat()
}

#[test]
fn a_wma_gives_its_descriptions_its_codec_and_its_length_less_the_preroll() {
    let file = [
        &[0u8; 16][..],
        &le64(0),
        &le64(0),
        &le64(0),
        &le64(50_000_000),
        &le64(0),
        &le64(2000),
        &[0; 4],
    ]
    .concat();
    let wave = [&le16(0x161)[..], &le16(2), &le32(44_100)].concat();
    let stream = [
        &guid("F8699E40-5B4D-11CF-A8FD-00805F5C442B")[..],
        &[0; 16],
        &le64(0),
        &le32(wave.len()),
        &le32(0),
        &le16(1),
        &[0; 4],
        &wave,
    ]
    .concat();
    let (title, author) = (utf16le("Şarkı\0"), utf16le("Biri\0"));
    let content = [
        &le16(title.len())[..],
        &le16(author.len()),
        &le16(0),
        &le16(0),
        &le16(0),
        &title,
        &author,
    ]
    .concat();
    let (name, value) = (utf16le("WM/AlbumTitle\0"), utf16le("Albüm\0"));
    let extended = [
        &le16(1)[..],
        &le16(name.len()),
        &name,
        &le16(0),
        &le16(value.len()),
        &value,
    ]
    .concat();
    let objects = [
        asf_object("8CABDCA1-A947-11CF-8EE4-00C00C205365", &file),
        asf_object("B7DC0791-A9B7-11CF-8EE6-00C00C205365", &stream),
        asf_object("75B22633-668E-11CF-A6D9-00AA0062CE6C", &content),
        asf_object("D2D0A440-E307-11D2-97F0-00A0C95EA850", &extended),
    ]
    .concat();
    let header = [
        &guid("75B22630-668E-11CF-A6D9-00AA0062CE6C")[..],
        &le64(30 + objects.len() as u64),
        &le32(4),
        &[1, 2],
        &objects,
    ]
    .concat();
    let info = read(&header);
    assert_eq!(
        (
            info.title.as_deref(),
            info.artist.as_deref(),
            info.album.as_deref()
        ),
        (Some("Şarkı"), Some("Biri"), Some("Albüm"))
    );
    assert_eq!(secs(&info), 3.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "WMA")]);
}

fn amf_number(key: &str, n: f64) -> Vec<u8> {
    [
        &be16(key.len())[..],
        key.as_bytes(),
        &[0],
        &n.to_bits().to_be_bytes(),
    ]
    .concat()
}

#[test]
fn a_flash_video_gives_what_its_metadata_says() {
    let meta = [
        &[2u8][..],
        &be16(10),
        b"onMetaData",
        &[8],
        &be32(5),
        &amf_number("duration", 12.5),
        &amf_number("width", 640.0),
        &amf_number("height", 360.0),
        &amf_number("videocodecid", 7.0),
        &amf_number("audiocodecid", 10.0),
        &[0, 0, 9],
    ]
    .concat();
    let size = meta.len() as u32;
    let tag = [
        &[18u8][..],
        &size.to_be_bytes()[1..],
        &[0; 7],
        &meta,
        &be32(11 + meta.len()),
    ]
    .concat();
    let file = [&b"FLV\x01\x05"[..], &be32(9), &be32(0), &tag].concat();
    let info = read(&file);
    assert_eq!(secs(&info), 12.5);
    assert_eq!(
        codecs(&info),
        [(Kind::Video, "H.264"), (Kind::Audio, "AAC")]
    );
    assert_eq!(info.first(Kind::Video).unwrap().size, Some((640, 360)));
}

fn riff_chunk(id: &[u8], body: &[u8]) -> Vec<u8> {
    [id, &le32(body.len()), body, &[0][..body.len() % 2]].concat()
}

#[test]
fn an_avi_gives_its_streams_its_picture_and_its_length() {
    let mut avih = vec![0u8; 56];
    avih[..4].copy_from_slice(&le32(40_000));
    avih[16..20].copy_from_slice(&le32(250));
    let mut vids = vec![0u8; 56];
    vids[..4].copy_from_slice(b"vids");
    vids[20..24].copy_from_slice(&le32(1));
    vids[24..28].copy_from_slice(&le32(25));
    vids[32..36].copy_from_slice(&le32(250));
    let mut bitmap = vec![0u8; 40];
    bitmap[4..8].copy_from_slice(&le32(320));
    bitmap[8..12].copy_from_slice(&le32(240));
    bitmap[16..20].copy_from_slice(b"XVID");
    let mut auds = vec![0u8; 56];
    auds[..4].copy_from_slice(b"auds");
    let strl = |h: &[u8], f: &[u8]| {
        riff_chunk(
            b"LIST",
            &[
                &b"strl"[..],
                &riff_chunk(b"strh", h),
                &riff_chunk(b"strf", f),
            ]
            .concat(),
        )
    };
    let hdrl = [
        &b"hdrl"[..],
        &riff_chunk(b"avih", &avih),
        &strl(&vids, &bitmap),
        &strl(&auds, &[&le16(0x55)[..], &[0; 16]].concat()),
    ]
    .concat();
    let body = [
        &b"AVI "[..],
        &riff_chunk(b"LIST", &hdrl),
        &riff_chunk(
            b"LIST",
            &[&b"INFO"[..], &riff_chunk(b"INAM", b"Film\0")].concat(),
        ),
        &riff_chunk(b"LIST", b"movi"),
    ]
    .concat();
    let info = read(&[&b"RIFF"[..], &le32(body.len()), &body].concat());
    assert_eq!(info.title.as_deref(), Some("Film"));
    assert_eq!(secs(&info), 10.0);
    assert_eq!(
        codecs(&info),
        [(Kind::Video, "MPEG-4"), (Kind::Audio, "MP3")]
    );
    assert_eq!(info.first(Kind::Video).unwrap().size, Some((320, 240)));
}

/// A transport packet on `pid`: a table starting in it, or a clock and nothing.
fn ts_packet(pid: u16, table: Option<&[u8]>, clock: Option<u64>) -> Vec<u8> {
    let mut p = vec![0xFFu8; 188];
    p[0] = 0x47;
    p[1] = (pid >> 8) as u8 & 0x1F | if table.is_some() { 0x40 } else { 0 };
    p[2] = pid as u8;
    p[3] = 0x10;
    if let Some(t) = table {
        p[3] = 0x10;
        p[4] = 0;
        p[5..5 + t.len()].copy_from_slice(t);
    }
    if let Some(base) = clock {
        p[3] = 0x20;
        p[4] = 183;
        p[5] = 0x10;
        let b = base;
        p[6..12].copy_from_slice(&[
            (b >> 25) as u8,
            (b >> 17) as u8,
            (b >> 9) as u8,
            (b >> 1) as u8,
            ((b & 1) << 7) as u8 | 0x7E,
            0,
        ]);
    }
    p
}

/// A table with its length filled in, and four bytes of check after.
fn section(id: u8, body: &[u8]) -> Vec<u8> {
    let len = body.len() + 5 + 4;
    [
        &[id][..],
        &be16(0xB000 | len),
        &[0, 1, 0xC1, 0, 0],
        body,
        &[0; 4],
    ]
    .concat()
}

#[test]
fn a_transport_stream_gives_its_programs_streams_languages_and_length() {
    let pat = section(0, &[0, 1, 0xE1, 0x00]);
    let es = |kind: u8, pid: u16, d: &[u8]| {
        [
            &[kind][..],
            &be16(0xE000 | pid as usize),
            &be16(0xF000 | d.len()),
            d,
        ]
        .concat()
    };
    let pmt = section(
        2,
        &[
            &be16(0xE000 | 0x101)[..],
            &be16(0xF000),
            &es(0x1B, 0x101, &[]),
            &es(0x0F, 0x102, &[0x0A, 4, b't', b'u', b'r', 0]),
            &es(0x06, 0x103, &[0x59, 8, b'e', b'n', b'g', 0x10, 0, 1, 0, 1]),
        ]
        .concat(),
    );
    let packets = [
        ts_packet(0, Some(&pat), None),
        ts_packet(0x100, Some(&pmt), None),
        ts_packet(0x101, None, Some(90_000)),
        ts_packet(0x101, None, None),
        ts_packet(0x101, None, Some(90_000 * 8)),
    ];
    for prefix in [0usize, 4] {
        let file: Vec<u8> = packets
            .iter()
            .flat_map(|p| [&vec![0u8; prefix][..], p].concat())
            .collect();
        let info = read(&file);
        assert_eq!(
            codecs(&info),
            [
                (Kind::Video, "H.264"),
                (Kind::Audio, "AAC"),
                (Kind::Subtitle, "DVB")
            ],
            "packets of {}",
            188 + prefix
        );
        assert_eq!(info.languages(Kind::Audio), ["tr"]);
        assert_eq!(info.languages(Kind::Subtitle), ["en"]);
        assert_eq!(secs(&info), 7.0);
    }
}

/// An MPEG-2 pack header with its clock at 90 kHz.
fn pack(scr: u64) -> Vec<u8> {
    vec![
        0,
        0,
        1,
        0xBA,
        0x44 | ((scr >> 27) & 0x38) as u8 | ((scr >> 28) & 3) as u8,
        (scr >> 20) as u8,
        ((scr >> 12) & 0xF8) as u8 | 4 | ((scr >> 13) & 3) as u8,
        (scr >> 5) as u8,
        ((scr << 3) & 0xF8) as u8 | 4,
        1,
        0x89,
        0xC3,
        0xF8,
        0,
    ]
}

/// A packet of an MPEG-2 program stream, its header empty.
fn pes(id: u8, payload: &[u8]) -> Vec<u8> {
    [
        &[0, 0, 1, id][..],
        &be16(payload.len() + 3),
        &[0x80, 0, 0],
        payload,
    ]
    .concat()
}

#[test]
fn a_program_stream_gives_its_streams_its_picture_and_its_length() {
    let sequence = [
        0, 0, 1, 0xB3, 0x2D, 0x02, 0x40, 0x33, 0, 0, 1, 0xB5, 0x14, 0x8A,
    ];
    let file = [
        pack(0),
        pes(0xE0, &sequence),
        pes(0xC0, &[0xFF, 0xFD, 0x90, 0]),
        pes(0xBD, &[0x80, 1, 0, 1]),
        pack(90_000 * 5),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(
        codecs(&info),
        [
            (Kind::Video, "MPEG-2"),
            (Kind::Audio, "MP2"),
            (Kind::Audio, "AC-3")
        ]
    );
    assert_eq!(info.first(Kind::Video).unwrap().size, Some((720, 576)));
    assert_eq!(secs(&info), 5.0);
}

fn ape_tag(items: &[(&str, &str)]) -> Vec<u8> {
    let body: Vec<u8> = items
        .iter()
        .flat_map(|(k, v)| {
            [
                &le32(v.len())[..],
                &le32(0),
                k.as_bytes(),
                &[0],
                v.as_bytes(),
            ]
            .concat()
        })
        .collect();
    let footer = [
        &b"APETAGEX"[..],
        &le32(2000),
        &le32(body.len() + 32),
        &le32(items.len()),
        &le32(0),
        &[0; 8],
    ]
    .concat();
    [body, footer].concat()
}

#[test]
fn a_wavpack_file_gives_its_length_and_its_ape_tag() {
    let mut block = vec![0u8; 32];
    block[..4].copy_from_slice(b"wvpk");
    block[8..10].copy_from_slice(&le16(0x410));
    block[12..16].copy_from_slice(&le32(88_200));
    block[24..28].copy_from_slice(&le32(9 << 23));
    let file = [
        block,
        vec![0; 100],
        ape_tag(&[("Title", "Kayıp"), ("Artist", "Biri")]),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(
        (info.title.as_deref(), info.artist.as_deref()),
        (Some("Kayıp"), Some("Biri"))
    );
    assert_eq!(secs(&info), 2.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "WavPack")]);
}

#[test]
fn monkeys_audio_and_tta_give_their_lengths() {
    let mut mac = vec![0u8; 52 + 24];
    mac[..4].copy_from_slice(b"MAC ");
    mac[4..6].copy_from_slice(&le16(3990));
    mac[8..12].copy_from_slice(&le32(52));
    mac[52 + 4..52 + 8].copy_from_slice(&le32(73_728));
    mac[52 + 8..52 + 12].copy_from_slice(&le32(58_572));
    mac[52 + 12..52 + 16].copy_from_slice(&le32(2));
    mac[52 + 20..52 + 24].copy_from_slice(&le32(44_100));
    let info = read(&mac);
    assert_eq!(secs(&info), 3.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "Monkey's Audio")]);

    let tta = [
        &b"TTA1"[..],
        &le16(1),
        &le16(2),
        &le16(16),
        &le32(48_000),
        &le32(96_000),
        &[0; 4],
    ]
    .concat();
    let info = read(&[&b"ID3\x04\0\0"[..], &synchsafe(0), &tta].concat());
    assert_eq!(secs(&info), 2.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "TTA")]);
}

#[test]
fn an_amr_recording_is_its_frames_counted() {
    // Fifty frames of 12.2 kbit/s: a byte saying so, then 31.
    let frame = [&[0x3C][..], &[0; 31]].concat();
    let file = [b"#!AMR\n".to_vec(), frame.repeat(50)].concat();
    let info = read(&file);
    assert_eq!(secs(&info), 1.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "AMR")]);
}

#[test]
fn an_au_file_gives_its_note_and_its_length() {
    let file = [
        &b".snd"[..],
        &be32(32),
        &be32(16_000),
        &be32(3),
        &be32(8000),
        &be32(1),
        b"bir not\0",
        &[0; 16_000],
    ]
    .concat();
    let info = read(&file);
    assert_eq!(info.comment.as_deref(), Some("bir not"));
    assert_eq!(secs(&info), 1.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "PCM")]);
}

fn caf_chunk(id: &[u8], body: &[u8]) -> Vec<u8> {
    [id, &(body.len() as u64).to_be_bytes(), body].concat()
}

#[test]
fn a_caf_gives_its_information_and_its_counted_frames() {
    let desc = [
        &48_000f64.to_bits().to_be_bytes()[..],
        b"aac ",
        &be32(0),
        &be32(0),
        &be32(1024),
        &be32(2),
        &be32(0),
    ]
    .concat();
    let pakt = [
        &94u64.to_be_bytes()[..],
        &96_000u64.to_be_bytes(),
        &be32(0),
        &be32(0),
    ]
    .concat();
    let info_chunk = [&be32(1)[..], b"title\0Kay\xC4\xB1t\0"].concat();
    let file = [
        &b"caff\0\x01\0\0"[..],
        &caf_chunk(b"desc", &desc),
        &caf_chunk(b"pakt", &pakt),
        &caf_chunk(b"info", &info_chunk),
        &caf_chunk(b"data", &[0; 8]),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Kayıt"));
    assert_eq!(secs(&info), 2.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "AAC")]);
}

#[test]
fn a_dsf_gives_its_rate_and_its_samples() {
    let file = [
        &b"DSD "[..],
        &le64(28),
        &le64(92),
        &le64(0),
        b"fmt ",
        &le64(52),
        &le32(1),
        &le32(0),
        &le32(2),
        &le32(2),
        &le32(2_822_400),
        &le32(1),
        &le64(2_822_400 * 3),
        &le32(4096),
        &le32(0),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(secs(&info), 3.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "DSD64")]);
}

fn rm_chunk(id: &[u8], body: &[u8]) -> Vec<u8> {
    [id, &be32(10 + body.len()), &[0, 0], body].concat()
}

#[test]
fn a_realmedia_file_gives_its_content_streams_and_length() {
    let mut prop = vec![0u8; 40];
    prop[20..24].copy_from_slice(&be32(4000));
    let title = b"Eski film";
    let cont = [&be16(title.len())[..], title, &be16(0), &be16(0), &be16(0)].concat();
    let media = |mime: &[u8], specific: &[u8]| {
        [
            &[0u8; 30][..],
            &[0],
            &[mime.len() as u8],
            mime,
            &be32(specific.len()),
            specific,
        ]
        .concat()
    };
    let video = [&be32(34)[..], b"VIDORV40", &be16(320), &be16(240), &[0; 20]].concat();
    let file = [
        rm_chunk(b".RMF", &[0, 0, 0, 0, 0, 0, 0, 4]),
        rm_chunk(b"PROP", &prop),
        rm_chunk(b"CONT", &cont),
        rm_chunk(b"MDPR", &media(b"video/x-pn-realvideo", &video)),
        rm_chunk(
            b"MDPR",
            &media(b"audio/x-pn-realaudio", b".ra\xFD\0\x05....cook"),
        ),
        rm_chunk(b"DATA", &[]),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(info.title.as_deref(), Some("Eski film"));
    assert_eq!(secs(&info), 4.0);
    assert_eq!(
        codecs(&info),
        [(Kind::Video, "RealVideo 4"), (Kind::Audio, "Cook")]
    );
    assert_eq!(info.first(Kind::Video).unwrap().size, Some((320, 240)));
}

#[test]
fn a_bare_ac3_stream_is_its_size_over_its_rate() {
    let frame = [0x0B, 0x77, 0, 0, 20, 8 << 3];
    let file = [&frame[..], &vec![0; 24_000 - frame.len()]].concat();
    let info = read(&file);
    assert_eq!(secs(&info), 1.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "AC-3")]);
}

#[test]
fn a_voc_file_adds_up_its_sound_blocks() {
    let block = [&[1u8, 0x42, 0x1F, 0][..], &[131, 0], &[0x80; 8000]].concat();
    let file = [
        &b"Creative Voice File\x1A"[..],
        &le16(26),
        &le16(0x010A),
        &le16(0x1129),
        &block,
        &[0],
    ]
    .concat();
    let info = read(&file);
    assert_eq!(secs(&info), 1.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "PCM")]);
}

#[test]
fn a_wave64_file_is_a_wav_by_its_guids() {
    let tail = [
        0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A,
    ];
    let fmt = [
        &le16(1)[..],
        &le16(1),
        &le32(8000),
        &le32(16_000),
        &le16(2),
        &le16(16),
    ]
    .concat();
    let chunk = |id: &[u8], body: &[u8]| [id, &tail, &le64(24 + body.len() as u64), body].concat();
    let file = [
        &b"riff\x2E\x91\xCF\x11\xA5\xD6\x28\xDB\x04\xC1\0\0"[..],
        &le64(0),
        b"wave",
        &tail,
        &chunk(b"fmt ", &fmt),
        &chunk(b"data", &[0; 32_000]),
    ]
    .concat();
    let info = read(&file);
    assert_eq!(secs(&info), 2.0);
    assert_eq!(codecs(&info), [(Kind::Audio, "PCM")]);
}

#[test]
fn a_files_first_bytes_say_whether_it_plays() {
    use scour_tags::media_of;
    let ts: Vec<u8> = (0..4).flat_map(|_| ts_packet(0x101, None, None)).collect();
    assert_eq!(media_of(&ts), Some(Kind::Video));
    assert_eq!(media_of(b"#!AMR\n\x3C"), Some(Kind::Audio));
    assert_eq!(media_of(b"\0\0\0\x18ftypM4A \0\0\0\0"), Some(Kind::Audio));
    assert_eq!(media_of(b"\0\0\0\x18ftypisom\0\0\0\0"), Some(Kind::Video));
    assert_eq!(media_of(b"\0\0\0\x18ftypheic\0\0\0\0"), None);
    assert_eq!(media_of(b"import { x } from './y';\n"), None);
    let theora = [&b"OggS"[..], &[0; 24], b"\x80theora"].concat();
    assert_eq!(media_of(&theora), Some(Kind::Video));
}
