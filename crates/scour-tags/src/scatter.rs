//! Small reads at many places in one file, many in flight at once. One at a
//! time, each waits out the disk's latency; side by side, an SSD answers
//! them together and a spinning disk orders them along its way.

use std::fs::File;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Reads in flight: where an SSD stops answering faster.
const IN_FLIGHT: usize = 32;

/// Places closer than this are read as one: less than a request costs.
const GAP: u64 = 64 << 10;
const MAX_SPAN: u64 = 1 << 20;

/// `len` bytes at each of `places`, as few reads as places near each other
/// allow: each place's bytes are the span they fell in, from that place on.
pub(crate) struct Spans {
    /// For each place, its span and where in it it starts.
    of: Vec<(usize, usize)>,
    read: Vec<Vec<u8>>,
}

impl Spans {
    pub(crate) fn read(file: &File, places: &[u64], len: usize) -> io::Result<Spans> {
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_unstable_by_key(|&k| places[k]);
        let mut spans: Vec<(u64, usize)> = Vec::new();
        let mut of = vec![(0, 0); places.len()];
        for k in order {
            let p = places[k];
            match spans.last_mut() {
                Some((start, n))
                    if p <= *start + *n as u64 + GAP && p + len as u64 - *start <= MAX_SPAN =>
                {
                    *n = (*n).max((p + len as u64 - *start) as usize);
                }
                _ => spans.push((p, len)),
            }
            let (start, _) = spans[spans.len() - 1];
            of[k] = (spans.len() - 1, (p - start) as usize);
        }
        let read = read_all(file, &spans)?;
        Ok(Spans { of, read })
    }

    /// The bytes from place `k` to its span's end.
    pub(crate) fn at(&self, k: usize) -> &[u8] {
        let (span, off) = self.of[k];
        self.read[span].get(off..).unwrap_or(&[])
    }
}

/// Each span's bytes, in their order; fewer at the end.
pub(crate) fn read_all(file: &File, places: &[(u64, usize)]) -> io::Result<Vec<Vec<u8>>> {
    let out: Vec<Mutex<Vec<u8>>> = places.iter().map(|_| Mutex::new(Vec::new())).collect();
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let workers = IN_FLIGHT.min(places.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut buf = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(at, len)) = places.get(i) else {
                        break;
                    };
                    buf.resize(len, 0);
                    match read_at(file, &mut buf, at) {
                        Ok(n) => {
                            if let Ok(mut slot) = out[i].lock() {
                                slot.extend_from_slice(&buf[..n]);
                            }
                        }
                        Err(e) => {
                            if let Ok(mut f) = failed.lock() {
                                f.get_or_insert(e);
                            }
                            break;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().ok().flatten() {
        return Err(e);
    }
    Ok(out
        .into_iter()
        .map(|m| m.into_inner().unwrap_or_default())
        .collect())
}

/// As many bytes as there are at `at`, to `buf`'s length.
fn read_at(file: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, &mut buf[got..], at + got as u64);
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, &mut buf[got..], at + got as u64);
        #[cfg(not(any(unix, windows)))]
        let n: io::Result<usize> = Err(io::ErrorKind::Unsupported.into());
        match n {
            Ok(0) => break,
            Ok(k) => got += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}
