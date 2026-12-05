use scour_archive::{Error, Format, Packing, extract_all, extract_one, format_of, list, make_zip};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// `hello/a.txt` and `hello/sub/b.txt`, dated 2026-12-05 10:30 UTC.
const STAMP: i64 = 1_796_466_600;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn tree(at: &Path) -> PathBuf {
    let root = at.join("hello");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "merhaba\n").unwrap();
    fs::write(root.join("sub/b.txt"), "ikinci\n").unwrap();
    root
}

fn files(members: &[scour_archive::Member]) -> Vec<(String, u64)> {
    let mut out: Vec<_> = members
        .iter()
        .filter(|m| !m.dir)
        .map(|m| (m.path.clone(), m.size))
        .collect();
    out.sort();
    out
}

fn expected() -> Vec<(String, u64)> {
    vec![("hello/a.txt".into(), 8), ("hello/sub/b.txt".into(), 7)]
}

#[test]
fn a_zip_made_here_lists_reads_and_unpacks_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(STAMP as u64 + 1);
    fs::File::options()
        .write(true)
        .open(root.join("a.txt"))
        .unwrap()
        .set_modified(at)
        .unwrap();
    let zip = dir.path().join("out.zip");
    let mut seen = Vec::new();
    let added = make_zip(&[root], &zip, &mut |p| {
        seen.push(p.to_path_buf());
        true
    })
    .unwrap();
    assert_eq!((added, seen.len()), (2, 2));
    assert_eq!(format_of(&zip).unwrap(), Some(Format::Zip));
    let members = list(&zip).unwrap();
    assert_eq!(files(&members), expected());
    assert!(members.iter().any(|m| m.dir && m.path == "hello/sub"));
    // To the second and in UTC, whatever the zone: the odd second survives.
    let a = members.iter().find(|m| m.path == "hello/a.txt").unwrap();
    assert_eq!(a.modified, Some(STAMP + 1));

    let one = dir.path().join("b.txt");
    assert_eq!(extract_one(&zip, "hello/sub/b.txt", &one).unwrap(), 7);
    assert_eq!(fs::read_to_string(&one).unwrap(), "ikinci\n");

    let into = dir.path().join("unpacked");
    let done = extract_all(&zip, &into, &mut |_| true).unwrap();
    assert_eq!((done.files, done.bytes), (2, 15));
    assert_eq!(
        fs::read_to_string(into.join("hello/a.txt")).unwrap(),
        "merhaba\n"
    );

    extract_all(&zip, &into, &mut |_| true).unwrap();
    assert_eq!(
        fs::read_to_string(into.join("hello/a (2).txt")).unwrap(),
        "merhaba\n",
        "nothing overwritten"
    );
}

#[test]
fn a_stopped_zip_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let zip = dir.path().join("out.zip");
    assert!(matches!(
        make_zip(&[root], &zip, &mut |_| false),
        Err(Error::Stopped)
    ));
    assert!(!zip.exists());
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        1,
        "no .part left"
    );
}

#[test]
fn every_packing_of_a_tar_and_a_7z_reads_alike() {
    for (name, format) in [
        ("tree.tar.xz", Format::Tar(Packing::Xz)),
        ("tree.tar.zst", Format::Tar(Packing::Zstd)),
        ("tree.7z", Format::SevenZip),
    ] {
        let archive = fixture(name);
        assert_eq!(format_of(&archive).unwrap(), Some(format), "{name}");
        let members = list(&archive).unwrap();
        assert_eq!(files(&members), expected(), "{name}");
        let a = members.iter().find(|m| m.path == "hello/a.txt").unwrap();
        assert_eq!(a.modified, Some(STAMP), "{name}");
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("b");
        extract_one(&archive, "hello/sub/b.txt", &out).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap(), "ikinci\n", "{name}");
        let done = extract_all(&archive, dir.path(), &mut |_| true).unwrap();
        assert_eq!(done.files, 2, "{name}");
    }
}

#[test]
fn a_gzipped_and_a_bzipped_tar_made_here_read_alike() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let mut plain = Vec::new();
    {
        let mut tar = tar::Builder::new(&mut plain);
        tar.append_dir_all("hello", &root).unwrap();
        tar.finish().unwrap();
    }
    let gz = dir.path().join("t.tgz");
    let mut enc = flate2::write::GzEncoder::new(
        fs::File::create(&gz).unwrap(),
        flate2::Compression::default(),
    );
    enc.write_all(&plain).unwrap();
    enc.finish().unwrap();
    let bz = dir.path().join("t.tar.bz2");
    let mut enc = bzip2::write::BzEncoder::new(
        fs::File::create(&bz).unwrap(),
        bzip2::Compression::default(),
    );
    enc.write_all(&plain).unwrap();
    enc.finish().unwrap();
    let raw = dir.path().join("t.tar");
    fs::write(&raw, &plain).unwrap();
    for (archive, packing) in [
        (gz, Packing::Gzip),
        (bz, Packing::Bzip2),
        (raw, Packing::Plain),
    ] {
        assert_eq!(format_of(&archive).unwrap(), Some(Format::Tar(packing)));
        assert_eq!(files(&list(&archive).unwrap()), expected());
    }
}

#[test]
fn a_file_gzipped_alone_holds_itself() {
    let dir = tempfile::tempdir().unwrap();
    let gz = dir.path().join("notes.txt.gz");
    let mut enc = flate2::write::GzEncoder::new(
        fs::File::create(&gz).unwrap(),
        flate2::Compression::default(),
    );
    enc.write_all(b"not bir\n").unwrap();
    enc.finish().unwrap();
    assert_eq!(format_of(&gz).unwrap(), Some(Format::Single(Packing::Gzip)));
    assert_eq!(list(&gz).unwrap()[0].path, "notes.txt");
    let out = dir.path().join("notes.txt");
    extract_one(&gz, "notes.txt", &out).unwrap();
    assert_eq!(fs::read_to_string(out).unwrap(), "not bir\n");
}

#[test]
fn a_member_that_climbs_out_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("evil.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    writer
        .start_file("../evil.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"x").unwrap();
    writer.finish().unwrap();
    let into = dir.path().join("in");
    assert!(matches!(
        extract_all(&zip, &into, &mut |_| true),
        Err(Error::Unsafe(_))
    ));
    assert!(!dir.path().join("evil.txt").exists());
}

#[test]
fn what_is_not_an_archive_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("a.txt");
    fs::write(&text, "merhaba").unwrap();
    assert_eq!(format_of(&text).unwrap(), None);
    assert!(matches!(list(&text), Err(Error::NotAnArchive)));
    assert!(matches!(
        extract_one(&fixture("tree.7z"), "nope", &text),
        Err(Error::Missing(_))
    ));
}
