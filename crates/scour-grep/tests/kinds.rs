//! Each kind of file read the way its kind is read: by what the caller says
//! it is, by its first bytes, by its encoding.

use scour_grep::{Budget, Class, File, Needle, Options, Outcome, Skip};

mod support;
use support::*;

fn one(needle: Needle, options: Options, name: &str, bytes: &[u8]) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    let file = put(dir.path(), name, bytes);
    scanner(needle, options, dir.path())
        .scan(&[file], &Budget::unlimited())
        .remove(0)
}

fn found_text(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Found { hits, .. } => &hits[0].text,
        other => panic!("not found: {other:?}"),
    }
}

#[test]
fn a_picture_is_not_opened_for_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = put(dir.path(), "a.txt", b"needle");
    file.class = Some(Class::HeaderOnly);
    let got = scanner(text("needle"), Options::default(), dir.path())
        .scan(std::slice::from_ref(&file), &Budget::unlimited());
    assert_eq!(got, [Outcome::Skipped(Skip::HeaderOnly)]);
    // Bytes are looked for everywhere, a picture included.
    let got = scanner(
        Needle::hex("6E 65").unwrap(),
        Options::default(),
        dir.path(),
    )
    .scan(&[file], &Budget::unlimited());
    assert!(matches!(got[0], Outcome::Found { .. }), "{got:?}");
}

#[test]
fn first_bytes_overrule_the_name() {
    let png = b"\x89PNG\r\n\x1A\nneedle";
    assert_eq!(
        one(text("needle"), Options::default(), "a.txt", png),
        Outcome::Skipped(Skip::HeaderOnly)
    );
    let pdf = b"%PDF-1.7\nneedle";
    assert_eq!(
        one(text("needle"), Options::default(), "a.txt", pdf),
        Outcome::Skipped(Skip::NoReader)
    );
    let binary = Options {
        binary: true,
        ..Options::default()
    };
    assert!(matches!(
        one(text("needle"), binary, "a.pdf", pdf),
        Outcome::Found { .. }
    ));
}

#[test]
fn hex_with_gaps_and_at_the_start() {
    let elf = b"\x7FELF\x02\x01\x01\0\0\0needle";
    let gap = Needle::hex("7F ?? 4C 46").unwrap();
    assert!(matches!(
        one(gap, Options::default(), "a", elf),
        Outcome::Found { .. }
    ));
    let start = Needle::hex("^45 4C 46").unwrap();
    assert_eq!(one(start, Options::default(), "a", elf), Outcome::Clean);
    let start = Needle::hex("^7F 45").unwrap();
    assert!(matches!(
        one(start, Options::default(), "a", elf),
        Outcome::Found { hits, .. } if hits[0].offset == 0
    ));
    // Only at the first byte, even when it recurs past the first buffer.
    let mut far = vec![b'x'; 3 << 20];
    far[2 << 20..(2 << 20) + 4].copy_from_slice(b"\x7FELF");
    assert_eq!(
        one(
            Needle::hex("^7F 45").unwrap(),
            Options::default(),
            "b",
            &far
        ),
        Outcome::Clean
    );
    assert_eq!(Needle::hex("?? ??"), None);
}

#[test]
fn a_turkish_file_in_1254_is_found_and_shown() {
    let legacy = b"ilk\nbu \xDEEH\xDDR g\xFCzel\nson";
    let got = one(text("şehir"), Options::default(), "eski.txt", legacy);
    assert_eq!(found_text(&got), "bu ŞEHİR güzel");
}

#[test]
fn a_decomposed_letter_is_the_same_letter() {
    let nfd = "bu s\u{327}ehir".as_bytes();
    let got = one(text("şehir"), Options::default(), "mac.txt", nfd);
    assert!(matches!(got, Outcome::Found { .. }), "{got:?}");
}

#[test]
fn rtf_is_read_for_its_text() {
    let rtf = br"{\rtf1\ansi\ansicpg1254{\fonttbl{\f0 Arial;}}\f0 Asliye Hukuk Mahkemesi'ne\par ikinci \'fe\'fd\'f0 sat\'fdr}";
    let got = one(text("mahkemesi'ne"), Options::default(), "a.rtf", rtf);
    assert_eq!(found_text(&got), "Asliye Hukuk Mahkemesi'ne");
    let got = one(text("satır"), Options::default(), "a.rtf", rtf);
    assert_eq!(found_text(&got), "ikinci şığ satır");
    // Font names are not the document's words.
    assert_eq!(
        one(text("arial"), Options::default(), "a.rtf", rtf),
        Outcome::Clean
    );
}

#[test]
fn sheet_names_comments_and_charts_are_read() {
    let xlsx = make_zip(&[
        ("[Content_Types].xml", 0, b"<Types/>"),
        (
            "xl/workbook.xml",
            8,
            b"<workbook><sheets><sheet name=\"Mahkeme listesi\"/></sheets></workbook>",
        ),
        ("xl/sharedStrings.xml", 8, b"<sst><si><t>bir</t></si></sst>"),
        (
            "xl/comments1.xml",
            8,
            b"<comments><t>bilirkisi notu</t></comments>",
        ),
    ]);
    for word in ["listesi", "bilirkisi"] {
        let got = one(text(word), Options::default(), "a.xlsx", &xlsx);
        assert!(matches!(got, Outcome::Found { .. }), "{word}: {got:?}");
    }
    let pptx = make_zip(&[
        ("ppt/presentation.xml", 0, b"<p/>"),
        ("ppt/slides/slide1.xml", 8, b"<a:t>bos</a:t>"),
        ("ppt/charts/chart1.xml", 8, b"<c:v>icra dairesi</c:v>"),
    ]);
    let got = one(text("dairesi"), Options::default(), "a.pptx", &pptx);
    assert!(matches!(got, Outcome::Found { .. }), "{got:?}");
}

#[test]
fn a_file_named_by_the_caller_carries_no_class() {
    let file = File::at("/nowhere");
    assert_eq!((file.size, file.class), (None, None));
}

#[cfg(unix)]
#[test]
fn a_link_is_not_read_through() {
    let dir = tempfile::tempdir().unwrap();
    let target = put(dir.path(), "real.txt", b"needle");
    let link = dir.path().join("link.txt");
    std::os::unix::fs::symlink(&target.path, &link).unwrap();
    let loop_ = dir.path().join("loop");
    std::os::unix::fs::symlink(&loop_, &loop_).unwrap();
    let got = scanner(text("needle"), Options::default(), dir.path()).scan(
        &[File::at(link), File::at(loop_), target],
        &Budget::unlimited(),
    );
    assert_eq!(got[0], Outcome::Skipped(Skip::NotAFile));
    assert_eq!(got[1], Outcome::Skipped(Skip::NotAFile));
    assert!(matches!(got[2], Outcome::Found { .. }));
}

#[test]
fn a_phrase_broken_across_lines_is_still_the_phrase() {
    let text_of = |s: &str| Needle::Text(s.into());
    let text = b"Ankara 3. Asliye\n  Hukuk Mahkemesi'ne\nbitti";
    let got = one(
        text_of("asliye hukuk mahkemesi"),
        Options::default(),
        "a.txt",
        text,
    );
    assert!(matches!(got, Outcome::Found { .. }), "{got:?}");
    let apart = b"asliye\n\nbaska\nhukuk";
    let got = one(text_of("asliye hukuk"), Options::default(), "b.txt", apart);
    assert_eq!(got, Outcome::Clean);
}

#[test]
fn a_phrase_spaced_with_no_break_spaces_is_the_phrase() {
    let text = "icra\u{a0}dairesi ve hukuk\u{2009}\u{a0}mahkemesi".as_bytes();
    for phrase in ["icra dairesi", "hukuk mahkemesi"] {
        let got = one(
            Needle::Text(phrase.into()),
            Options::default(),
            "a.txt",
            text,
        );
        assert!(matches!(got, Outcome::Found { .. }), "{phrase}: {got:?}");
    }
}

/// What a scan does to the files it reads, from the kernel's side.
#[cfg(target_os = "linux")]
mod side_effects {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// A file whose access time is ten days old: older than its change, so
    /// even `relatime` updates it on the next read.
    fn aged(dir: &std::path::Path, name: &str) -> File {
        let file = put(dir, name, b"one needle here");
        let old = SystemTime::now() - Duration::from_secs(10 * 86_400);
        let f = std::fs::File::options()
            .write(true)
            .open(&file.path)
            .unwrap();
        f.set_times(std::fs::FileTimes::new().set_accessed(old))
            .unwrap();
        file
    }

    fn accessed(file: &File) -> SystemTime {
        std::fs::metadata(&file.path).unwrap().accessed().unwrap()
    }

    #[test]
    fn reading_leaves_access_times_alone() {
        // tmpfs keeps access times; the disks here are mounted `noatime`.
        let dir = tempfile::tempdir_in("/dev/shm")
            .or_else(|_| tempfile::tempdir())
            .unwrap();
        let control = aged(dir.path(), "control.txt");
        let before = accessed(&control);
        std::fs::read(&control.path).unwrap();
        if accessed(&control) == before {
            eprintln!("this filesystem records no reads; nothing to observe");
            return;
        }
        let file = aged(dir.path(), "a.txt");
        let before = accessed(&file);
        let got = scanner(text("needle"), Options::default(), dir.path())
            .scan(std::slice::from_ref(&file), &Budget::unlimited());
        assert!(matches!(got[0], Outcome::Found { .. }));
        assert_eq!(accessed(&file), before);
    }

    #[test]
    fn nothing_is_opened_for_writing() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<File> = (0..20)
            .map(|i| put(dir.path(), &format!("f{i}.txt"), b"needle"))
            .collect();
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK) };
        let path = std::ffi::CString::new(dir.path().as_os_str().as_encoded_bytes()).unwrap();
        let mask = libc::IN_CLOSE_WRITE | libc::IN_CLOSE_NOWRITE | libc::IN_MODIFY;
        assert!(unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) } >= 0);
        scanner(text("needle"), Options::default(), dir.path()).scan(&files, &Budget::unlimited());
        let (mut wrote, mut read) = (0, 0);
        let mut buf = [0u8; 8192];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            let mut at = 0usize;
            while at < n as usize {
                let ev: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(buf.as_ptr().add(at).cast()) };
                if ev.mask & (libc::IN_CLOSE_WRITE | libc::IN_MODIFY) != 0 {
                    wrote += 1;
                }
                if ev.mask & libc::IN_CLOSE_NOWRITE != 0 {
                    read += 1;
                }
                at += size_of::<libc::inotify_event>() + ev.len as usize;
            }
        }
        unsafe { libc::close(fd) };
        assert_eq!(wrote, 0);
        assert!(read >= 20, "{read} closed after reading");
    }
}

#[test]
fn a_document_s_markup_is_searched_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let docx = make_zip(&[
        ("[Content_Types].xml", 8, b"<Types/>"),
        (
            "word/document.xml",
            8,
            b"<w:document><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Karar</w:t></w:r></w:p></w:body></w:document>",
        ),
    ]);
    let files = [put(dir.path(), "a.docx", &docx)];
    let read = |needle: &str, markup: bool| {
        let options = Options {
            markup,
            ..Options::default()
        };
        scanner(text(needle), options, dir.path()).scan(&files, &Budget::unlimited())[0].clone()
    };
    // The words, either way; the tags only when the markup is asked for.
    assert!(matches!(read("karar", false), Outcome::Found { .. }));
    assert_eq!(read("w:rPr", false), Outcome::Clean);
    match read("w:rPr", true) {
        Outcome::Found { hits, .. } => assert!(hits[0].text.contains("<w:rPr>"), "{:?}", hits[0]),
        other => panic!("{other:?}"),
    }
    assert!(matches!(read("karar", true), Outcome::Found { .. }));
}

#[test]
fn a_find_in_a_document_s_body_knows_the_body_s_length() {
    let docx = make_zip(&[
        ("[Content_Types].xml", 8, b"<Types/>"),
        (
            "word/document.xml",
            8,
            b"<w:document><w:body><w:p><w:t>bir iki uc dort karar bes</w:t></w:p></w:body></w:document>",
        ),
        ("word/header1.xml", 8, b"<w:hdr><w:t>ust karar</w:t></w:hdr>"),
    ]);
    let first = |word: &str, bytes: &[u8], name: &str| match one(
        text(word),
        Options::default(),
        name,
        bytes,
    ) {
        Outcome::Found { hits, .. } => hits[0].clone(),
        other => panic!("{word}: {other:?}"),
    };
    // The body's find, placed in the body; the header's, on every page, is not.
    let body = first("dort", &docx, "a.docx");
    let len = body.text_len.expect("the body's length");
    assert!(body.offset < len, "{body:?}");
    assert_eq!(first("ust", &docx, "a.docx").text_len, None);
    // A slide is one page of many: its own text says nothing of where it falls.
    let pptx = make_zip(&[
        ("ppt/presentation.xml", 0, b"<p/>"),
        ("ppt/slides/slide1.xml", 8, b"<a:t>karar</a:t>"),
    ]);
    assert_eq!(first("karar", &pptx, "a.pptx").text_len, None);
}

#[test]
fn a_song_is_searched_by_its_tags_and_not_its_sound() {
    let frame =
        |id: &[u8], body: &[u8]| [id, &(body.len() as u32).to_be_bytes(), &[0, 0], body].concat();
    let frames = [
        frame(b"TIT2", b"\x00Gidemem"),
        frame(b"USLT", b"\x00tur\x00bir s\xF6z"),
    ]
    .concat();
    let size = frames.len();
    let head = [
        b'I',
        b'D',
        b'3',
        3,
        0,
        0,
        0,
        0,
        (size >> 7) as u8 & 0x7F,
        size as u8 & 0x7F,
    ];
    let song = [&head[..], &frames, b"needle in the sound itself"].concat();
    let dir = tempfile::tempdir().unwrap();
    let mut file = put(dir.path(), "a.mp3", &song);
    file.class = Some(Class::Tagged);
    let scan = |needle| {
        scanner(needle, Options::default(), dir.path())
            .scan(std::slice::from_ref(&file), &Budget::unlimited())
            .remove(0)
    };
    assert_eq!(found_text(&scan(text("gidemem"))), "Gidemem");
    assert_eq!(
        found_text(&scan(text("söz"))),
        "bir söz",
        "lyrics are words too"
    );
    assert_eq!(
        scan(text("needle")),
        Outcome::Clean,
        "the sound is not read for words"
    );
    let mut bare = put(dir.path(), "b.mp3", b"\xFF\xFB\x90\x00");
    bare.class = Some(Class::Tagged);
    let got =
        scanner(text("x"), Options::default(), dir.path()).scan(&[bare], &Budget::unlimited());
    assert_eq!(
        got,
        [Outcome::Skipped(Skip::HeaderOnly)],
        "no tags, nothing to read"
    );
}

/// A Matroska film of one subtitle line, `said`, indexed by its cues.
fn film(said: &[u8]) -> Vec<u8> {
    fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
        [
            id,
            &[0x40 | (body.len() >> 8) as u8, body.len() as u8],
            body,
        ]
        .concat()
    }
    let four = |id: &[u8], n: usize| el(id, &(n as u32).to_be_bytes());
    let entry = [
        el(&[0xD7], &[2]),
        el(&[0x83], &[0x11]),
        el(&[0x86], b"S_TEXT/UTF8"),
    ]
    .concat();
    let tracks = el(&[0x16, 0x54, 0xAE, 0x6B], &el(&[0xAE], &entry));
    let timecode = el(&[0xE7], &[0]);
    let cues = |cluster: usize| {
        let place = [
            four(&[0xF7], 2),
            four(&[0xF1], cluster),
            four(&[0xF0], timecode.len()),
        ]
        .concat();
        el(
            &[0x1C, 0x53, 0xBB, 0x6B],
            &el(&[0xBB], &[four(&[0xB3], 0), el(&[0xB7], &place)].concat()),
        )
    };
    let at = tracks.len() + cues(0).len();
    let block = el(&[0xA3], &[&[0x82, 0, 0, 0x80][..], said].concat());
    let cluster = el(
        &[0x1F, 0x43, 0xB6, 0x75],
        &[timecode.clone(), block].concat(),
    );
    let open = [
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ];
    let segment = [&open[..], &tracks, &cues(at), &cluster].concat();
    [
        el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska")),
        segment,
    ]
    .concat()
}

/// Texts kept in memory, counting what was kept and what was found kept.
#[derive(Default)]
struct Kept {
    words: std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, scour_grep::DocText>>,
    hits: std::sync::atomic::AtomicUsize,
}

impl scour_grep::Texts for Kept {
    fn kept(&self, doc: &scour_grep::Doc<'_>) -> Option<scour_grep::DocText> {
        let got = self.words.lock().unwrap().get(doc.path).cloned();
        if got.is_some() {
            self.hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        got
    }
    fn read(&self, _: &scour_grep::Doc<'_>, _: &[u8]) -> scour_grep::DocText {
        scour_grep::DocText::Broken
    }
    fn keep(&self, doc: &scour_grep::Doc<'_>, text: &scour_grep::DocText) {
        self.words
            .lock()
            .unwrap()
            .insert(doc.path.to_path_buf(), text.clone());
    }
}

#[test]
fn a_films_subtitles_are_its_words_read_once_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = put(dir.path(), "film.mkv", &film("Kimse yok mu?".as_bytes()));
    file.class = Some(Class::Tagged);
    let kept = std::sync::Arc::new(Kept::default());
    let scan = || {
        scanner(text("kimse"), Options::default(), dir.path())
            .reading_documents(Some(kept.clone()))
            .scan(std::slice::from_ref(&file), &Budget::unlimited())
            .remove(0)
    };
    assert_eq!(found_text(&scan()), "Kimse yok mu?");
    assert_eq!(kept.hits.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert_eq!(found_text(&scan()), "Kimse yok mu?");
    assert_eq!(
        kept.hits.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the second time from what was kept"
    );
}

/// Whether the first page of the file at `path` is in the page cache.
#[cfg(target_os = "linux")]
fn cached(path: &std::path::Path) -> bool {
    use std::os::fd::AsRawFd as _;
    let file = std::fs::File::open(path).unwrap();
    // SAFETY: one page of a file mapped read-only, asked about, unmapped.
    unsafe {
        let at = libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        );
        let mut seen = [0u8; 1];
        libc::mincore(at, 4096, seen.as_mut_ptr());
        libc::munmap(at, 4096);
        seen[0] & 1 != 0
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_search_lets_go_of_what_it_brought_into_the_cache_and_no_more() {
    use std::os::fd::AsRawFd as _;
    // The target's own folder: /tmp is memory, where pages are never let go.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let file = put(dir.path(), "a.txt", &b"line of text\n".repeat(80_000));
    let evict = || {
        let f = std::fs::File::open(&file.path).unwrap();
        f.sync_all().unwrap();
        // SAFETY: an open descriptor, the whole file, advice only.
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    };
    evict();
    if cached(&file.path) {
        return; // a file system that keeps no pages apart: nothing to show
    }
    let scan = || {
        scanner(text("absent"), Options::default(), dir.path())
            .scan(std::slice::from_ref(&file), &Budget::unlimited())
    };
    assert_eq!(scan(), [Outcome::Clean]);
    assert!(!cached(&file.path), "read cold, let go");
    std::fs::read(&file.path).unwrap();
    assert_eq!(scan(), [Outcome::Clean]);
    assert!(cached(&file.path), "cached before by somebody else, left");
}

#[test]
fn a_songs_tags_are_kept_and_its_file_not_opened_again() {
    let frame =
        |id: &[u8], body: &[u8]| [id, &(body.len() as u32).to_be_bytes(), &[0, 0], body].concat();
    let frames = frame(b"TIT2", b"\x00Gidemem");
    let size = frames.len();
    let head = [
        b'I',
        b'D',
        b'3',
        3,
        0,
        0,
        0,
        0,
        (size >> 7) as u8 & 0x7F,
        size as u8 & 0x7F,
    ];
    let dir = tempfile::tempdir().unwrap();
    let mut file = put(
        dir.path(),
        "a.mp3",
        &[&head[..], &frames, b"sound"].concat(),
    );
    file.class = Some(Class::Tagged);
    let kept = std::sync::Arc::new(Kept::default());
    let scan = || {
        scanner(text("gidemem"), Options::default(), dir.path())
            .reading_documents(Some(kept.clone()))
            .scan(std::slice::from_ref(&file), &Budget::unlimited())
            .remove(0)
    };
    assert_eq!(found_text(&scan()), "Gidemem");
    assert_eq!(found_text(&scan()), "Gidemem");
    assert_eq!(
        kept.hits.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the second time from what was kept"
    );
}

#[test]
fn a_film_larger_than_the_limit_is_still_read_for_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = put(dir.path(), "film.mkv", &film(b"Kimse yok mu?"));
    file.class = Some(Class::Tagged);
    file.size = Some(50 << 30);
    let options = Options {
        max_size: 1 << 20,
        ..Options::default()
    };
    let got = scanner(text("kimse"), options, dir.path())
        .scan(std::slice::from_ref(&file), &Budget::unlimited());
    assert_eq!(found_text(&got[0]), "Kimse yok mu?");
}

/// A database the `sqlite3` program wrote; `None` where it is not installed.
fn sqlite(dir: &std::path::Path, script: &str) -> Option<Vec<u8>> {
    let program = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("sqlite3"))
            .find(|p| p.is_file())
    })?;
    let path = dir.join("made.db");
    let ok = std::process::Command::new(program)
        .arg(&path)
        .arg(script)
        .status()
        .is_ok_and(|s| s.success());
    let bytes = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    bytes.filter(|_| ok)
}

#[test]
fn a_database_is_searched_by_its_rows_when_asked_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let Some(db) = sqlite(
        dir.path(),
        "CREATE TABLE mesaj (id INTEGER PRIMARY KEY, kimden TEXT, metin TEXT);\
         INSERT INTO mesaj VALUES (1, 'Ali', 'yarın görüşürüz'), (2, 'Ayşe', 'dosyayı gönderdim');",
    ) else {
        return;
    };
    let file = put(dir.path(), "chat.sqlite", &db);
    let kept = std::sync::Arc::new(Kept::default());
    let scan = |databases: bool| {
        let options = Options {
            databases,
            ..Options::default()
        };
        scanner(text("gönderdim"), options, dir.path())
            .reading_documents(Some(kept.clone()))
            .scan(std::slice::from_ref(&file), &Budget::unlimited())
            .remove(0)
    };
    assert_eq!(
        scan(false),
        Outcome::Skipped(Skip::Binary),
        "not asked for: a binary file"
    );
    assert_eq!(
        found_text(&scan(true)),
        "mesaj · kimden: Ayşe · metin: dosyayı gönderdim"
    );
    assert_eq!(
        found_text(&scan(true)),
        "mesaj · kimden: Ayşe · metin: dosyayı gönderdim"
    );
    assert_eq!(
        kept.hits.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the second time from what was kept"
    );
}

#[test]
fn any_other_database_is_searched_by_the_text_in_it() {
    let dir = tempfile::tempdir().unwrap();
    // Access writes its text as UTF-16, among bytes that are not text.
    let mut bytes = vec![0u8, 1, 0, 0];
    bytes.extend(b"Standard Jet DB\0\0\x01\x02\x03");
    bytes.extend("Müşteri Adı".encode_utf16().flat_map(u16::to_le_bytes));
    bytes.extend([0, 0, 7, 9, 0, 0]);
    let file = put(dir.path(), "kayit.mdb", &bytes);
    let options = Options {
        databases: true,
        ..Options::default()
    };
    let got = scanner(text("müşteri"), options, dir.path())
        .scan(std::slice::from_ref(&file), &Budget::unlimited());
    assert_eq!(found_text(&got[0]), "Müşteri Adı");
}
