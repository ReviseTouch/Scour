//! One entry of an archive, as every reader describes it.

/// A file or folder inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Its path inside, `/` between parts, no leading `/`, no trailing one.
    pub path: String,
    pub dir: bool,
    /// Bytes once unpacked.
    pub size: u64,
    /// Bytes as stored, where the format says.
    pub packed: Option<u64>,
    /// Seconds since 1970, UTC, where the format says.
    pub modified: Option<i64>,
    pub encrypted: bool,
}

impl Member {
    /// The last part of its path.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// A member's path as stored, made plain: `\` read as `/`, `./` and the
/// leading and trailing `/` dropped.
pub(crate) fn tidy(stored: &str) -> String {
    let path = stored.replace('\\', "/");
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Seconds since 1970 for a civil date and time, UTC.
pub(crate) fn unix_seconds(year: i64, month: u32, day: u32, h: u32, m: u32, s: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + i64::from(h) * 3600 + i64::from(m) * 60 + i64::from(s)
}

/// The zone's offset from UTC in seconds at `secs`, daylight saving known:
/// an MS-DOS time is the wall clock where the archive was made, and is read
/// as this machine's.
#[cfg(unix)]
pub(crate) fn local_offset(secs: i64) -> i64 {
    let t = secs as libc::time_t;
    // SAFETY: `tm` is plain data the call fills; `localtime_r` writes only
    // into it and reads only `t`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64
}

#[cfg(not(unix))]
pub(crate) fn local_offset(_secs: i64) -> i64 {
    0
}

/// A wall-clock time, as seconds counted as if it were UTC, made UTC.
pub(crate) fn from_wall(wall: i64) -> i64 {
    wall - local_offset(wall - local_offset(wall))
}

/// An MS-DOS date and time packed in one number, as zip and rar keep them.
#[cfg_attr(not(feature = "rar"), allow(dead_code))]
pub(crate) fn dos_seconds(packed: u32) -> Option<i64> {
    let (date, time) = (packed >> 16, packed & 0xffff);
    let (month, day) = ((date >> 5) & 0xf, date & 0x1f);
    if month == 0 || day == 0 {
        return None;
    }
    let year = 1980 + i64::from(date >> 9);
    Some(from_wall(unix_seconds(
        year,
        month,
        day,
        time >> 11,
        (time >> 5) & 0x3f,
        (time & 0x1f) * 2,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_civil_date_is_counted_from_1970() {
        assert_eq!(unix_seconds(1970, 1, 1, 0, 0, 0), 0);
        assert_eq!(unix_seconds(2026, 12, 5, 10, 30, 0), 1_796_466_600);
        assert_eq!(unix_seconds(2000, 2, 29, 0, 0, 0), 951_782_400);
    }

    #[test]
    fn a_stored_path_is_made_plain() {
        assert_eq!(tidy("./a//b/"), "a/b");
        assert_eq!(tidy("\\dir\\file.txt"), "dir/file.txt");
    }

    #[test]
    fn a_dos_time_reads_as_its_date_on_this_wall_clock() {
        let packed = ((2026 - 1980) << 25) | (12 << 21) | (5 << 16) | (10 << 11) | (30 << 5);
        let utc = dos_seconds(packed).unwrap();
        assert_eq!(
            utc + local_offset(utc),
            unix_seconds(2026, 12, 5, 10, 30, 0)
        );
        assert_eq!(dos_seconds(0), None);
    }
}
