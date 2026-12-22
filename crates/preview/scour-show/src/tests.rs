use crate::page::{Bytes, Sent};
use crate::panel::{self, Plan};
use crate::picture::{self, jpeg_orientation};
use crate::tile::{self, Tile};
use crate::{File, Look, thumbs};
use std::path::{Path, PathBuf};

/// A file of a test's own, gone with it.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str, bytes: &[u8]) -> Temp {
        let dir = std::env::temp_dir().join(format!("scour-show-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
        Temp(dir.join(name))
    }

    fn name(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn file(&self) -> File<'_> {
        File {
            name: self.name(),
            path: &self.0,
            member: false,
            video: false,
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
    <rect width="10" height="10" fill="#ff0000"/>
    <rect x="10" width="10" height="10" fill="#0000ff" fill-opacity="0.5"/>
</svg>"##;

/// A plain 2 × 1 picture as PPM, which no browser draws.
const PPM: &[u8] = b"P6\n2 1\n255\n\xff\0\0\0\xff\0";

fn look(shape: &str, head: &str) -> Look {
    Look {
        shape: shape.into(),
        head: head.into(),
        ..Look::default()
    }
}

#[test]
fn a_system_picture_of_the_wrong_length_is_none() {
    let of = |width, height, bytes| {
        picture::from_system(thumbs::native::Picture {
            width,
            height,
            rgba: vec![0; bytes],
        })
    };
    assert!(of(0, 2, 0).is_none());
    assert!(of(2, 2, 12).is_none());
    let ok = of(2, 1, 8).expect("2 × 1");
    assert_eq!((ok.width, ok.height), (2, 1));
}

#[test]
fn an_svg_is_drawn_to_the_side_asked_in_straight_colour() {
    let svg = Temp::new("drawn.svg", SVG.as_bytes());
    let got = picture::direct(svg.file(), 200).expect("drawn");
    // Up from 20 × 10, as a drawing is, to the side asked.
    assert_eq!((got.width, got.height), (200, 100));
    let at = |x: usize, y: usize| &got.rgba[(y * 200 + x) * 4..][..4];
    assert_eq!(at(50, 50), [255, 0, 0, 255]);
    // Half see-through blue stays full blue, not premultiplied to half.
    assert_eq!(at(150, 50)[..3], [0, 0, 255]);
    assert!((127..=128).contains(&at(150, 50)[3]));
}

#[test]
fn exif_orientation_reads_both_endiannesses() {
    // Minimal JPEG with APP1 Exif (big-endian MM, 1 IFD entry: tag 0x0112 = 6).
    let mut jpg = vec![
        0xff, 0xd8, 0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0x00, 0x2a,
        0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x06, 0x00, 0x00, 0x00, 0x00, 0xff, 0xd9,
    ];
    assert_eq!(jpeg_orientation(&jpg), 6);

    // Little-endian II, tag 0x0112 = 3.
    jpg[12..36].copy_from_slice(&[
        b'I', b'I', 0x2a, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    assert_eq!(jpeg_orientation(&jpg), 3);
}

#[test]
fn a_kind_with_no_pictures_is_not_looked_up() {
    assert_eq!(tile::of("/a/holiday.png", "code", false), Tile::Nothing);
    // A drawing is made here before any thumbnailer is thought of.
    assert_eq!(tile::of("/a/logo.svg", "image", false), Tile::Direct);
}

#[test]
fn with_no_thumbnailer_a_picture_or_a_video_is_made_here() {
    let left = |name, video| tile::without_a_thumbnailer(name, video);
    assert_eq!(left("/a/shot.jpg", false), Tile::Direct);
    assert_eq!(left("/a/clip.mp4", true), Tile::Direct);
    assert_eq!(left("/a/notes.txt", false), Tile::Nothing);
}

#[test]
fn a_member_of_an_archive_has_no_thumbnail_of_its_own() {
    let inside = File {
        name: "/a/box.zip!/shot.ppm",
        path: Path::new("/a/box.zip!/shot.ppm"),
        member: true,
        video: false,
    };
    assert!(!tile::is_kept(inside, "image"));
    assert!(!tile::may_be_made(inside, "image"));
    let outside = File {
        member: false,
        ..inside
    };
    assert!(tile::may_be_made(outside, "image"));
}

#[test]
fn a_browser_gets_text_as_text_and_a_picture_it_cannot_draw_as_png() {
    let words = Temp::new("notes.txt", b"hello");
    let sent = Sent::of(words.file(), false);
    assert!(!sent.is_paged() && !sent.is_drawn());
    assert_eq!(sent.bytes(false), Bytes::Text);

    let drawn = Temp::new("shot.ppm", PPM);
    let sent = Sent::of(drawn.file(), false);
    assert!(sent.is_drawn());
    let shown = sent.shown(&look("none", ""));
    assert_eq!((&*shown.shape, &*shown.kind), ("image", "image/png"));
    let png = sent.picture(None, "image", None).expect("drawn");
    assert!(png.starts_with(b"\x89PNG"));

    // By its name a picture, by its bytes not: the service's word stands.
    let false_one = Temp::new("table.hdr", b"NROWS 1\n");
    let sent = Sent::of(false_one.file(), false);
    assert!(!sent.is_drawn());
    assert_eq!(sent.shown(&look("text", "NROWS")).shape, "text");
}

#[test]
fn a_folder_is_sent_as_nothing_whatever_its_name() {
    let dir = std::env::temp_dir();
    let sent = Sent::of(
        File {
            name: "/a/folder.ppm",
            path: &dir,
            member: false,
            video: false,
        },
        true,
    );
    assert!(!sent.is_drawn() && !sent.is_paged());
    assert_eq!(sent.bytes(true), Bytes::Nothing);
}

#[test]
fn a_panel_shows_words_unless_they_draw_a_picture() {
    let words = Temp::new("notes.txt", b"hello");
    let got = panel::of(words.file(), &look("text", "hello"), "", 480);
    assert_eq!((got.plan, got.opens), (Plan::Words, false));

    let xpm = "/* XPM */\nstatic char *a[] = {\n\"1 1 1 1\",\n\"a c #ff0000\",\n\"a\"};\n";
    let drawn = Temp::new("icon.xpm", xpm.as_bytes());
    let got = panel::of(drawn.file(), &look("text", xpm), "", 480);
    assert!(matches!(got.plan, Plan::Drawn { picture: true, .. }));
}

#[test]
fn a_packed_file_opens_as_folders_and_keeps_a_preview_it_has() {
    let packed = Temp::new("box.zip", b"PK\x03\x04");
    let opens = |l: Look| Look { opens: true, ..l };
    let bare = panel::of(packed.file(), &opens(look("none", "")), "", 480);
    assert_eq!((bare.plan, bare.opens), (Plan::Folders, false));
    let worded = panel::of(packed.file(), &opens(look("text", "words")), "", 480);
    assert_eq!((worded.plan, worded.opens), (Plan::Words, true));
}

#[test]
fn only_a_document_that_flows_whatever_its_bytes_is_asked_for_early() {
    assert!(panel::flows("letter.docx"));
    assert!(!panel::flows("letter.txt"));
    // A name binaries share: the service reads its bytes and says.
    assert!(!panel::flows_at_once("libc.so.6"));
}
