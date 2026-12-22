use super::*;

#[test]
fn a_position_reads_as_a_players_clock() {
    let s = Duration::from_secs;
    assert_eq!(clock(s(0)), "0:00");
    assert_eq!(clock(s(65)), "1:05");
    assert_eq!(clock(s(12 * 60 + 40)), "12:40");
    assert_eq!(clock(s(3723)), "1:02:03");
    assert_eq!(clock(Duration::from_millis(999)), "0:00");
}

/// A file that is not there fails, says so, and the thread ends with the
/// player: nothing waits on it.
#[test]
fn a_file_that_is_not_there_fails_and_says_so() {
    let p = Player::open(Path::new("/nowhere/at/all.mp4"), (320, 240));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let s = loop {
        let s = p.status();
        if s.failed.is_some() || std::time::Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(!s.playing);
    assert!(s.failed.is_some(), "{s:?}");
    assert!(p.take_frame().is_none());
}

/// Minimal 1x1 white JPEG for an AVI MJPEG fixture.
const TINY_JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06, 0x07, 0x06, 0x05, 0x08, 0x07, 0x07,
    0x07, 0x09, 0x09, 0x08, 0x0a, 0x0c, 0x14, 0x0d, 0x0c, 0x0b, 0x0b, 0x0c, 0x19, 0x12, 0x13, 0x0f,
    0x14, 0x1d, 0x1a, 0x1f, 0x1e, 0x1d, 0x1a, 0x1c, 0x1c, 0x20, 0x24, 0x2e, 0x27, 0x20, 0x22, 0x2c,
    0x23, 0x1c, 0x1c, 0x28, 0x37, 0x29, 0x2c, 0x30, 0x31, 0x34, 0x34, 0x34, 0x1f, 0x27, 0x39, 0x3d,
    0x38, 0x32, 0x3c, 0x2e, 0x33, 0x34, 0x32, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01,
    0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0xff, 0xc4, 0x00, 0x14, 0x10, 0x01,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0xfb, 0xd5, 0xff, 0xd9,
];

fn make_avi_mjpeg() -> Vec<u8> {
    let mut strh = vec![0u8; 56];
    strh[0..4].copy_from_slice(b"vids");
    strh[4..8].copy_from_slice(b"MJPG");
    strh[20..24].copy_from_slice(&1u32.to_le_bytes());
    strh[24..28].copy_from_slice(&10u32.to_le_bytes());
    strh[32..36].copy_from_slice(&2u32.to_le_bytes());

    let mut strf = vec![0u8; 40];
    strf[0..4].copy_from_slice(&40u32.to_le_bytes());
    strf[4..8].copy_from_slice(&1u32.to_le_bytes());
    strf[8..12].copy_from_slice(&1u32.to_le_bytes());
    strf[12..14].copy_from_slice(&1u16.to_le_bytes());
    strf[14..16].copy_from_slice(&24u16.to_le_bytes());
    strf[16..20].copy_from_slice(b"MJPG");

    let chunk = |tag: &[u8; 4], body: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + body.len() + 1);
        out.extend_from_slice(tag);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    };
    let list = |kind: &[u8; 4], parts: &[Vec<u8>]| -> Vec<u8> {
        let mut body = kind.to_vec();
        for p in parts {
            body.extend_from_slice(p);
        }
        chunk(b"LIST", &body)
    };

    let strl = list(b"strl", &[chunk(b"strh", &strh), chunk(b"strf", &strf)]);
    let hdrl = list(b"hdrl", &[strl]);
    let movi = list(
        b"movi",
        &[chunk(b"00dc", TINY_JPEG), chunk(b"00dc", TINY_JPEG)],
    );
    let mut riff_body = b"AVI ".to_vec();
    riff_body.extend_from_slice(&hdrl);
    riff_body.extend_from_slice(&movi);
    chunk(b"RIFF", &riff_body)
}

fn make_wav_sine() -> Vec<u8> {
    let rate = 8_000u32;
    let frames = 1_600usize;
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let v = ((i as f32 * 0.2).sin() * 16_000.0) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    let mut fmt = Vec::with_capacity(16);
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * 2).to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());

    let mut out = b"RIFF".to_vec();
    let total = 4 + (8 + fmt.len()) + (8 + pcm.len());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

#[test]
fn pure_rust_fallback_extracts_first_frame_and_plays_avi() {
    let p = std::env::temp_dir().join(format!("scour-media-{}.avi", std::process::id()));
    std::fs::write(&p, make_avi_mjpeg()).unwrap();

    let poster = first_frame(&p, 128).expect("first frame decoded");
    assert_eq!((poster.width, poster.height), (1, 1));
    assert_eq!(poster.rgba.len(), 4);

    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Shared::default());
    let link = Link {
        shared: Arc::clone(&shared),
    };
    let _ = tx.send(Command::Quit);
    let handled = fallback::run(
        &p,
        (128, 128),
        Desired {
            playing: false,
            muted: true,
            seek: None,
        },
        &rx,
        &link,
    );
    let _ = std::fs::remove_file(&p);
    assert!(handled);
    let st = shared.status.lock().unwrap().clone();
    assert!(st.ready);
    assert_eq!(st.video, Some((1, 1)));
}

#[test]
fn pure_rust_fallback_computes_audio_waveform() {
    let p = std::env::temp_dir().join(format!("scour-media-{}.wav", std::process::id()));
    std::fs::write(&p, make_wav_sine()).unwrap();
    let stop = AtomicBool::new(false);
    let bars = fallback::waveform(&p, 16, &stop);
    let _ = std::fs::remove_file(&p);
    let bars = bars.expect("waveform decoded");
    assert_eq!(bars.len(), 16);
    assert!(bars.iter().any(|&v| v > 0.5));
}
