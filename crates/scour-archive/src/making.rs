//! A zip made of files and folders, deflated.

use crate::Error;
use crate::zipfile::fault;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use zip::write::FullFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// A zip at `to` holding each of `sources` under its own name, a folder with
/// everything in it; links are left out. `go_on` sees each file before it is
/// added; a no stops with [`Error::Stopped`]. Written beside `to` and moved
/// into place, so a stopped or failed zip leaves nothing. The files added.
pub fn make_zip(
    sources: &[PathBuf],
    to: &Path,
    go_on: &mut dyn FnMut(&Path) -> bool,
) -> Result<u64, Error> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let made = (|| {
        let mut zip = ZipWriter::new(File::create(&part)?);
        let mut added = 0;
        for source in sources {
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            add(&mut zip, source, &name, go_on, &mut added)?;
        }
        zip.finish().map_err(fault)?;
        Ok(added)
    })();
    match made.and_then(|n| std::fs::rename(&part, to).map(|()| n).map_err(Error::from)) {
        Ok(n) => Ok(n),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn add(
    zip: &mut ZipWriter<File>,
    path: &Path,
    name: &str,
    go_on: &mut dyn FnMut(&Path) -> bool,
    added: &mut u64,
) -> Result<(), Error> {
    let meta = std::fs::symlink_metadata(path)?;
    let secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    let mut options = FullFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(secs.and_then(stamp).unwrap_or_default());
    // The time to the second and in UTC, as Info-ZIP and 7-Zip write it
    // beside the MS-DOS one: flag 1, the modification time alone.
    if let Some(t) = secs.and_then(|s| u32::try_from(s).ok()) {
        let mut field = vec![1u8];
        field.extend_from_slice(&t.to_le_bytes());
        options
            .add_extra_field(0x5455, field, false)
            .map_err(fault)?;
    }
    if meta.is_dir() {
        zip.add_directory(format!("{name}/"), options)
            .map_err(fault)?;
        let mut children: Vec<_> = std::fs::read_dir(path)?.collect::<io::Result<_>>()?;
        children.sort_by_key(|c| c.file_name());
        for child in children {
            let child_name = format!("{name}/{}", child.file_name().to_string_lossy());
            add(zip, &child.path(), &child_name, go_on, added)?;
        }
    } else if meta.is_file() {
        if !go_on(path) {
            return Err(Error::Stopped);
        }
        zip.start_file(name, options).map_err(fault)?;
        io::copy(&mut File::open(path)?, zip)?;
        *added += 1;
    }
    Ok(())
}

/// The file's time as MS-DOS keeps it: the wall clock here, to the even
/// second, 1980 on; what every zip tool shows when the UTC field is missing.
fn stamp(secs: i64) -> Option<DateTime> {
    let secs = secs + crate::member::local_offset(secs);
    let (y, mo, d) = civil(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    let (h, mi, se) = ((s / 3600) as u8, ((s / 60) % 60) as u8, (s % 60) as u8);
    DateTime::from_date_and_time(u16::try_from(y).ok()?, mo, d, h, mi, se).ok()
}

/// The civil date of a day counted from 1970.
fn civil(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_day_count_reads_back_as_its_date() {
        assert_eq!(super::civil(0), (1970, 1, 1));
        assert_eq!(super::civil(20_792), (2026, 12, 5));
        assert_eq!(super::civil(11_016), (2000, 2, 29));
    }
}
