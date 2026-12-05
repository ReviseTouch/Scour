use scour_explorer::{
    Bin, Bookmarks, Conflict, Desk, Opened, Pane, Place, Progress, copy, delete, move_to,
    new_folder, rename, space, weigh,
};
use std::fs;
use std::path::{Path, PathBuf};

fn tree(at: &Path) -> PathBuf {
    let root = at.join("hello");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "merhaba\n").unwrap();
    fs::write(root.join("sub/b.txt"), "ikinci\n").unwrap();
    root
}

fn names(pane: &Pane) -> Vec<String> {
    pane.entries().iter().map(|e| e.name.clone()).collect()
}

fn all(_: &Progress) -> bool {
    true
}

#[test]
fn a_pane_walks_into_a_zip_opens_a_member_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let zip = dir.path().join("t.zip");
    scour_archive::make_zip(&[root], &zip, &mut |_| true).unwrap();
    let mut pane = Pane::new(
        Place::Folder(dir.path().to_path_buf()),
        dir.path().join("cache"),
    );
    pane.refresh().unwrap();
    assert_eq!(names(&pane), ["hello", "t.zip"], "folders first");

    let entry = pane.entries()[1].clone();
    assert_eq!(pane.open(&entry).unwrap(), Opened::Moved);
    assert_eq!(
        pane.place(),
        &Place::Archive {
            file: zip.clone(),
            inner: String::new()
        }
    );
    assert_eq!(names(&pane), ["hello"]);
    let hello = pane.entries()[0].clone();
    pane.open(&hello).unwrap();
    assert_eq!(names(&pane), ["sub", "a.txt"]);
    let a = pane.entries()[1].clone();
    let Opened::File(out) = pane.open(&a).unwrap() else {
        panic!("a file opens as a file")
    };
    assert_eq!(fs::read_to_string(&out).unwrap(), "merhaba\n");
    assert!(out.starts_with(dir.path().join("cache")));

    assert!(pane.up().unwrap());
    assert_eq!(
        pane.place(),
        &Place::Archive {
            file: zip.clone(),
            inner: String::new()
        }
    );
    assert!(pane.up().unwrap());
    assert_eq!(pane.place(), &Place::Folder(dir.path().to_path_buf()));
    assert!(pane.back().unwrap());
    assert_eq!(
        pane.place(),
        &Place::Archive {
            file: zip.clone(),
            inner: String::new()
        }
    );
    assert!(pane.forward().unwrap());
    assert_eq!(pane.place(), &Place::Folder(dir.path().to_path_buf()));
}

#[test]
fn a_place_that_cannot_be_read_leaves_the_pane_where_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut pane = Pane::new(
        Place::Folder(dir.path().to_path_buf()),
        dir.path().join("cache"),
    );
    pane.refresh().unwrap();
    assert!(pane.go(Place::Folder(dir.path().join("nope"))).is_err());
    assert_eq!(pane.place(), &Place::Folder(dir.path().to_path_buf()));
    assert!(!pane.back().unwrap(), "nothing to go back to");
}

#[test]
fn hidden_files_and_the_choice_follow_the_pane() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["img10.jpg", "img2.jpg", ".gizli"] {
        fs::write(dir.path().join(name), "x").unwrap();
    }
    let mut pane = Pane::new(
        Place::Folder(dir.path().to_path_buf()),
        dir.path().join("c"),
    );
    pane.refresh().unwrap();
    assert_eq!(names(&pane), ["img2.jpg", "img10.jpg"]);
    pane.toggle("img10.jpg");
    pane.show_hidden = true;
    pane.refresh().unwrap();
    assert_eq!(names(&pane), [".gizli", "img2.jpg", "img10.jpg"]);
    assert_eq!(pane.chosen().len(), 1);
    fs::remove_file(dir.path().join("img10.jpg")).unwrap();
    pane.refresh().unwrap();
    assert!(pane.chosen().is_empty(), "a vanished file is not chosen");
}

#[test]
fn a_taken_name_is_skipped_replaced_or_kept_beside() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let into = dir.path().join("into");
    fs::create_dir_all(into.join("hello")).unwrap();
    fs::write(into.join("hello/a.txt"), "eski\n").unwrap();
    fs::write(into.join("hello/kalan"), "").unwrap();

    let r = copy(std::slice::from_ref(&root), &into, Conflict::Skip, &mut all).unwrap();
    assert_eq!((r.files, r.skipped.len()), (0, 1));

    let r = copy(
        &[root.join("a.txt")],
        &into.join("hello"),
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert_eq!(r.files, 1);
    assert_eq!(
        fs::read_to_string(into.join("hello/a (2).txt")).unwrap(),
        "merhaba\n"
    );

    let r = copy(
        std::slice::from_ref(&root),
        &into,
        Conflict::Replace,
        &mut all,
    )
    .unwrap();
    assert_eq!((r.files, r.bytes), (2, 15), "{r:?}");
    assert_eq!(
        fs::read_to_string(into.join("hello/a.txt")).unwrap(),
        "merhaba\n"
    );
    assert!(
        into.join("hello/kalan").exists(),
        "a folder is merged, not swapped"
    );
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "merhaba\n",
        "the source stays"
    );

    let r = copy(
        std::slice::from_ref(&root),
        &into,
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert_eq!(r.dirs, 2);
    assert!(into.join("hello (2)/sub/b.txt").exists());
}

#[test]
fn a_folder_does_not_go_inside_itself() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let r = copy(
        std::slice::from_ref(&root),
        &root.join("sub"),
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert_eq!(r.failed.len(), 1);
    let r = move_to(
        std::slice::from_ref(&root),
        &root,
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert_eq!(r.failed.len(), 1);
    assert!(root.join("a.txt").exists());
}

#[test]
fn a_copy_stopped_halfway_leaves_no_half_file() {
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("big.bin");
    fs::write(&big, vec![7u8; 3 << 20]).unwrap();
    let into = dir.path().join("into");
    fs::create_dir(&into).unwrap();
    let mut calls = 0;
    let r = copy(&[big], &into, Conflict::KeepBoth, &mut |p| {
        calls += 1;
        assert_eq!(p.total_bytes, 3 << 20);
        calls < 2
    })
    .unwrap();
    assert!(r.stopped);
    assert_eq!(
        fs::read_dir(&into).unwrap().count(),
        0,
        "no .part, no half file"
    );
}

#[test]
fn a_move_renames_on_one_disk_and_copies_across_two() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let into = dir.path().join("into");
    fs::create_dir(&into).unwrap();
    let r = move_to(
        std::slice::from_ref(&root),
        &into,
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert_eq!((r.files, r.bytes), (2, 15));
    assert!(!root.exists());
    assert!(into.join("hello/sub/b.txt").exists());

    // Two disks: /dev/shm against the temp folder, when they differ here.
    let Ok(shm) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    if device(shm.path()) == device(dir.path()) {
        return;
    }
    let r = move_to(
        &[into.join("hello")],
        shm.path(),
        Conflict::KeepBoth,
        &mut all,
    )
    .unwrap();
    assert!(r.failed.is_empty(), "{r:?}");
    assert_eq!(r.files, 2);
    assert!(
        !into.join("hello").exists(),
        "the source is gone after the copy"
    );
    assert_eq!(
        fs::read_to_string(shm.path().join("hello/a.txt")).unwrap(),
        "merhaba\n"
    );
}

#[cfg(unix)]
fn device(path: &Path) -> u64 {
    std::os::unix::fs::MetadataExt::dev(&fs::metadata(path).unwrap())
}

#[cfg(not(unix))]
fn device(_: &Path) -> u64 {
    0
}

#[test]
fn renaming_and_a_new_folder_refuse_a_taken_or_bad_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    assert!(rename(&root.join("a.txt"), "sub").is_err());
    assert!(rename(&root.join("a.txt"), "x/y").is_err());
    let to = rename(&root.join("a.txt"), "A.txt").unwrap();
    assert_eq!(fs::read_to_string(to).unwrap(), "merhaba\n");
    assert!(new_folder(&root, "sub").is_err());
    assert!(new_folder(&root, "yeni").unwrap().is_dir());
    let r = delete(&[root.join("sub"), root.join("nope")]);
    assert_eq!((r.files, r.dirs, r.failed.len()), (1, 1, 1));
}

#[test]
fn the_bin_takes_a_folder_and_gives_it_back_where_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = tree(dir.path());
    let bin_dir = dir.path().join("bin");
    let mut bin = Bin::open(&bin_dir).unwrap();
    let sub = bin.put(&root.join("sub")).unwrap();
    let a = bin.put(&root.join("a.txt")).unwrap();
    assert!(!root.join("sub").exists());
    assert_eq!(
        (sub.dir, sub.bytes, a.name()),
        (true, 7, "a.txt".to_owned())
    );

    let bin = Bin::open(&bin_dir).unwrap();
    assert_eq!(bin.items().len(), 2, "kept across opening");
    assert_eq!(bin.bytes(), 15);

    let mut bin = bin;
    fs::write(root.join("a.txt"), "yeni\n").unwrap();
    let back = bin.restore(&a.id).unwrap();
    assert_eq!(back, root.join("a (2).txt"), "the name was taken since");
    assert_eq!(fs::read_to_string(back).unwrap(), "merhaba\n");
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        bin.restore(&sub.id).unwrap(),
        root.join("sub"),
        "its folder is made again"
    );
    assert!(root.join("sub/b.txt").exists());

    bin.put(&root.join("sub")).unwrap();
    assert_eq!(bin.empty(i64::MAX).unwrap(), 1);
    assert!(bin.items().is_empty());
    assert_eq!(fs::read_dir(bin_dir.join("files")).unwrap().count(), 0);
}

#[test]
fn bookmarks_survive_a_tab_in_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("conf/bookmarks");
    let mut marks = Bookmarks::load(&file).unwrap();
    marks
        .add(Path::new("/storage/emulated/0/Download"))
        .unwrap();
    marks.add(Path::new("/storage/emulated/0/DCIM")).unwrap();
    marks.add(Path::new("/storage/emulated/0/DCIM")).unwrap();
    marks
        .rename(Path::new("/storage/emulated/0/DCIM"), "Kamera\tfotoğraf")
        .unwrap();
    marks.reorder(1, 0).unwrap();
    let again = Bookmarks::load(&file).unwrap();
    assert_eq!(again.items(), marks.items());
    assert_eq!(again.items()[0].name, "Kamera\tfotoğraf");
    assert_eq!(again.items().len(), 2);
}

#[test]
fn tabs_and_the_pane_beside() {
    let dir = tempfile::tempdir().unwrap();
    let pane = |p: &Path| Pane::new(Place::Folder(p.to_path_buf()), dir.path().join("c"));
    let mut desk = Desk::new(pane(dir.path()));
    let second = desk.open(pane(Path::new("/")));
    assert_eq!(desk.front_index(), second);
    desk.split(Some(0));
    assert_eq!(
        desk.other().unwrap().place(),
        &Place::Folder(dir.path().to_path_buf())
    );
    desk.switch(0);
    assert_eq!(
        desk.other().unwrap().place(),
        &Place::Folder("/".into()),
        "the two swap"
    );
    desk.close(1);
    assert!(desk.other().is_none());
    desk.close(0);
    assert_eq!(desk.tabs().len(), 1, "the last tab stays");
}

#[test]
fn the_disk_and_what_fills_it() {
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path());
    fs::write(dir.path().join("big"), vec![0u8; 4096]).unwrap();
    let (weights, whole) = weigh(dir.path(), &mut |_| true).unwrap();
    assert!(whole);
    assert_eq!(weights[0].name, "big");
    assert_eq!(
        (weights[1].name.as_str(), weights[1].files, weights[1].bytes),
        ("hello", 2, 15)
    );
    if cfg!(unix) {
        let s = space(dir.path()).unwrap();
        assert!(
            s.total >= s.free && s.free >= s.available && s.total > 0,
            "{s:?}"
        );
    }
}
