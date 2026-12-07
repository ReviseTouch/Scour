//! The zone on Windows, from the system's own rules for the year in question:
//! a summer file from before a rule changed is read at the offset it had then.

use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
    GetTimeZoneInformationForYear, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
};

/// Seconds from 1601-01-01, where a `FILETIME` starts, to the Unix epoch.
const FROM_1601: i64 = 11_644_473_600;
/// `FILETIME` ticks of 100 ns in a second.
const TICKS: i64 = 10_000_000;

/// Each year's rules, asked of the system once: a list of rows reads the
/// registry once per year it spans, not once per row.
static YEARS: Mutex<Vec<(u16, TIME_ZONE_INFORMATION)>> = Mutex::new(Vec::new());

/// Seconds east of UTC at `secs` in this machine's zone.
pub fn offset(secs: i64) -> Option<i64> {
    let zone = rules(system_time(secs)?.wYear)?;
    offset_in(&zone, secs)
}

/// Seconds east of UTC at `secs` in `zone`: the half a test can pin.
pub fn offset_in(zone: &TIME_ZONE_INFORMATION, secs: i64) -> Option<i64> {
    let utc = system_time(secs)?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: plain structs; the call reads the first two, writes the third.
    if unsafe { SystemTimeToTzSpecificLocalTime(zone, &utc, &mut local) } == 0 {
        return None;
    }
    Some(seconds(&local)? - secs)
}

fn rules(year: u16) -> Option<TIME_ZONE_INFORMATION> {
    let mut years = YEARS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, zone)) = years.iter().find(|(y, _)| *y == year) {
        return Some(*zone);
    }
    let mut dynamic = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: each call fills a plain struct it is handed and keeps nothing.
    if unsafe { GetDynamicTimeZoneInformation(&mut dynamic) } == TIME_ZONE_ID_INVALID {
        return None;
    }
    let mut zone = TIME_ZONE_INFORMATION::default();
    if unsafe { GetTimeZoneInformationForYear(year, &dynamic, &mut zone) } == 0 {
        return None;
    }
    years.push((year, zone));
    Some(zone)
}

/// A Unix time as the calendar fields the zone calls take; none before 1601.
fn system_time(secs: i64) -> Option<SYSTEMTIME> {
    let ticks = u64::try_from(secs.checked_add(FROM_1601)?.checked_mul(TICKS)?).ok()?;
    let at = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut fields = SYSTEMTIME::default();
    // SAFETY: plain structs; the call reads one and writes the other.
    (unsafe { FileTimeToSystemTime(&at, &mut fields) } != 0).then_some(fields)
}

/// Calendar fields back to a Unix time, read as if they were UTC.
fn seconds(fields: &SYSTEMTIME) -> Option<i64> {
    let mut at = FILETIME::default();
    // SAFETY: plain structs; the call reads one and writes the other.
    if unsafe { SystemTimeToFileTime(fields, &mut at) } == 0 {
        return None;
    }
    let ticks = (u64::from(at.dwHighDateTime) << 32) | u64::from(at.dwLowDateTime);
    Some(i64::try_from(ticks).ok()? / TICKS - FROM_1601)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;

    #[test]
    fn a_zone_without_summer_time_is_one_offset_all_year() {
        let istanbul = TIME_ZONE_INFORMATION {
            Bias: -180,
            ..Default::default()
        };
        assert_eq!(
            offset_in(&istanbul, 1_736_942_400),
            Some(3 * 3600),
            "January"
        );
        assert_eq!(offset_in(&istanbul, 1_752_580_800), Some(3 * 3600), "July");
    }

    #[test]
    fn a_zone_with_summer_time_moves_with_the_date() {
        // Central Europe: last Sunday of March 02:00 to last Sunday of October 03:00.
        let sunday = |month, hour| SYSTEMTIME {
            wMonth: month,
            wDayOfWeek: 0,
            wDay: 5,
            wHour: hour,
            ..Default::default()
        };
        let berlin = TIME_ZONE_INFORMATION {
            Bias: -60,
            StandardDate: sunday(10, 3),
            DaylightDate: sunday(3, 2),
            DaylightBias: -60,
            ..Default::default()
        };
        assert_eq!(offset_in(&berlin, 1_736_942_400), Some(3600), "2025-01-15");
        assert_eq!(offset_in(&berlin, 1_752_580_800), Some(7200), "2025-07-15");
    }

    /// What the system's plainest conversion says for this moment. A machine
    /// in Istanbul printing UTC fails here.
    #[test]
    fn now_is_read_in_the_zone_the_system_reports() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a clock after 1970")
            .as_secs() as i64;
        let ticks = ((now + FROM_1601) * TICKS) as u64;
        let utc = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut local = FILETIME::default();
        // SAFETY: plain structs; the call reads one and writes the other.
        assert_ne!(unsafe { FileTimeToLocalFileTime(&utc, &mut local) }, 0);
        let local = (u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime);
        let said = (local as i64 - ticks as i64) / TICKS;
        assert_eq!(offset(now), Some(said));
        assert_eq!(crate::format::local_offset(now), said);
    }
}
