//! A PDF's words, by `pdf_oxide`, page by page and within a time.

use std::time::{Duration, Instant};

/// Past this a document's later pages are left unread: the pages read are
/// its words, and a search does not wait on one file.
const MOST_TIME: Duration = Duration::from_secs(5);

/// The words of `bytes`, at most `cap` bytes of them.
pub(crate) fn words(bytes: &[u8], cap: usize) -> Result<String, String> {
    let mut bytes = bytes.to_vec();
    mend_headers(&mut bytes);
    let doc = pdf_oxide::PdfDocument::from_bytes(bytes).map_err(|e| e.to_string())?;
    if doc.is_encrypted() {
        return Err("encrypted".into());
    }
    let pages = doc.page_count().map_err(|e| e.to_string())?;
    let began = Instant::now();
    let mut out = String::new();
    for page in 0..pages {
        out.push_str(&doc.extract_text(page).map_err(|e| e.to_string())?);
        out.push('\n');
        if out.len() >= cap || began.elapsed() > MOST_TIME {
            break;
        }
    }
    Ok(out)
}

/// An object's header ended by a bare CR — `12 0 obj\r<<…` — made to end
/// in a LF, which PDF holds the same. `pdf_oxide` reads a header to the next
/// LF, and in a file written so that LF can lie megabytes on: one book with
/// eleven thousand highlights took 160 s to read, and takes 2 s mended. The
/// length is kept, so every offset in the file still points where it did.
pub(crate) fn mend_headers(bytes: &mut [u8]) -> usize {
    let at: Vec<usize> = memchr::memmem::find_iter(bytes, b" obj\r")
        .filter(|&i| bytes.get(i + 5) != Some(&b'\n') && opens_a_line(bytes, i))
        .collect();
    for &i in &at {
        bytes[i + 4] = b'\n';
    }
    at.len()
}

/// Whether the ` obj` at `i` follows `N G` at a line's start.
fn opens_a_line(bytes: &[u8], i: usize) -> bool {
    let start = bytes[..i]
        .iter()
        .rposition(|&c| c == b'\r' || c == b'\n')
        .map_or(0, |p| p + 1);
    let mut words = bytes[start..i].split(|&c| c == b' ');
    let number =
        |w: Option<&[u8]>| w.is_some_and(|w| !w.is_empty() && w.iter().all(u8::is_ascii_digit));
    number(words.next()) && number(words.next()) && words.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::mend_headers;

    #[test]
    fn a_header_ended_by_a_bare_cr_ends_in_a_lf() {
        let mut b = b"%PDF\r12 0 obj\r<</A 1>>\rendobj\r7 0 obj\r\n<<>>\rx 3 0 obj\r".to_vec();
        let len = b.len();
        assert_eq!(mend_headers(&mut b), 1);
        assert_eq!(b.len(), len);
        assert!(
            b.starts_with(b"%PDF\r12 0 obj\n<<"),
            "{:?}",
            String::from_utf8_lossy(&b)
        );
        assert!(
            b.ends_with(b"7 0 obj\r\n<<>>\rx 3 0 obj\r"),
            "a CRLF, and a header not opening its line, kept"
        );
    }
}
