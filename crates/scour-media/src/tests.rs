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
