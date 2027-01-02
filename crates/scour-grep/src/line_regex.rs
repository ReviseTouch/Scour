//! A regular expression read a line at a time, in whichever encoding the
//! text is: a find never goes past the end of its line.

use memchr::{memchr, memrchr};
use regex::bytes::{Matches, Regex, RegexBuilder};
use regex_syntax::ParserBuilder;
use regex_syntax::hir::{
    Class, ClassBytes, ClassBytesRange, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look,
};

use crate::excerpt::Kind;
use crate::inner::inner_literals;
use crate::pattern::{BadPattern, is_utf8};

const BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Debug)]
pub(crate) struct LineRegex {
    whole: Regex,
    /// What a line must hold for `whole` to be asked about it.
    inner: Option<Regex>,
}

impl LineRegex {
    pub(crate) fn new(pattern: &str, exact_case: bool) -> Result<LineRegex, BadPattern> {
        let bad = |e: &dyn std::fmt::Display| BadPattern::Regex(e.to_string());
        let hir = ParserBuilder::new()
            .utf8(false)
            .case_insensitive(!exact_case)
            .multi_line(true)
            .build()
            .parse(pattern)
            .map_err(|e| bad(&e))?;
        let end = if names_a_return(&hir) {
            Look::EndLF
        } else {
            Look::EndCRLF
        };
        let hir = within_a_line(hir, end)?;
        let built = |expr: &str| RegexBuilder::new(expr).build().map_err(|e| bad(&e));
        // `\A` and `\z` are the text's ends, not the ends of a line cut from it.
        let looks = hir.properties().look_set();
        let ends = looks.contains(Look::Start) || looks.contains(Look::End);
        let inner = inner_literals(&hir).filter(|_| !ends).map(|found| {
            let each = found.iter().map(|l| Hir::literal(l.clone())).collect();
            built(&Hir::alternation(each).to_string())
        });
        Ok(LineRegex {
            whole: built(&hir.to_string())?,
            inner: inner.transpose()?,
        })
    }

    pub(crate) fn whole(&self) -> &Regex {
        &self.whole
    }

    /// The span of every find in `hay`, in order. `words`: it is UTF-8, and
    /// is not checked.
    pub(crate) fn finds<'a>(
        &'a self,
        kind: Kind,
        hay: &'a [u8],
        words: bool,
    ) -> Box<dyn Iterator<Item = (usize, usize)> + 'a> {
        match kind {
            Kind::Binary => Box::new(self.over(hay)),
            Kind::Wide(big) => Box::new(self.in_utf16(hay, big).into_iter()),
            Kind::Text => {
                // `^` is after a byte-order mark, not before it.
                let skipped = if hay.starts_with(BOM) { BOM.len() } else { 0 };
                let found = self
                    .over(&hay[skipped..])
                    .map(move |(start, end)| (start + skipped, end + skipped));
                if words || is_utf8(hay) {
                    return Box::new(found);
                }
                // One damaged byte does not make a file Turkish: both readings.
                let mut both: Vec<_> = found.collect();
                both.extend(self.in_1254(hay));
                Box::new(joined(both).into_iter())
            }
        }
    }

    fn over<'a>(&'a self, hay: &'a [u8]) -> Finds<'a> {
        Finds {
            regex: self,
            hay,
            at: 0,
            line: None,
        }
    }

    fn in_utf16(&self, hay: &[u8], big: bool) -> Vec<(usize, usize)> {
        let marked = matches!(hay, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]);
        let skipped = if marked { 2 } else { 0 };
        let units = hay[skipped..].as_chunks::<2>().0.iter().map(|&unit| {
            if big {
                u16::from_be_bytes(unit)
            } else {
                u16::from_le_bytes(unit)
            }
        });
        let text: String = char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        self.placed(&text, skipped, |c| c.len_utf16() * 2)
    }

    /// Every byte of the code page is one character.
    fn in_1254(&self, hay: &[u8]) -> Vec<(usize, usize)> {
        self.placed(&scour_extract::cp1254_decode(hay), 0, |_| 1)
    }

    /// The finds in `text`, as places in the bytes it was decoded from:
    /// `skipped` of them, then `width` for each character.
    fn placed(
        &self,
        text: &str,
        skipped: usize,
        width: impl Fn(char) -> usize,
    ) -> Vec<(usize, usize)> {
        let mut chars = text.chars();
        let (mut read, mut place) = (0, skipped);
        let mut place_of = |at: usize| {
            while read < at {
                let Some(c) = chars.next() else { break };
                read += c.len_utf8();
                place += width(c);
            }
            place
        };
        self.over(text.as_bytes())
            .map(|(start, end)| (place_of(start), place_of(end)))
            .collect()
    }
}

/// Overlapping spans made one, in order.
fn joined(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    spans.sort_unstable();
    spans.dedup_by(|next, kept| {
        let same = next.0 < kept.1;
        if same {
            kept.1 = kept.1.max(next.1);
        }
        same
    });
    spans
}

struct Finds<'a> {
    regex: &'a LineRegex,
    hay: &'a [u8],
    /// Where the next line to look at begins.
    at: usize,
    /// The finds of the stretch being read, where it begins and where the
    /// next one does.
    line: Option<(usize, Matches<'a, 'a>, usize)>,
}

impl Finds<'_> {
    /// The next line holding what every match does; without such letters, all
    /// that is left. False at the end.
    fn step(&mut self) -> bool {
        let hay = self.hay;
        let (from, to) = match &self.regex.inner {
            _ if self.at >= hay.len() => return false,
            None => (self.at, hay.len()),
            Some(inner) => {
                let Some(held) = inner.find_at(hay, self.at) else {
                    return false;
                };
                let before = &hay[self.at..held.start()];
                (
                    self.at + memrchr(b'\n', before).map_or(0, |i| i + 1),
                    memchr(b'\n', &hay[held.end()..]).map_or(hay.len(), |i| held.end() + i + 1),
                )
            }
        };
        self.line = Some((from, self.regex.whole.find_iter(&hay[from..to]), to));
        true
    }
}

impl Iterator for Finds<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<(usize, usize)> {
        loop {
            if let Some((from, finds, next)) = &mut self.line {
                if let Some(m) = finds.find(|m| !m.is_empty()) {
                    let (start, mut end) = (*from + m.start(), *from + m.end());
                    // `.*` goes to the end of a line, not into its `\r\n`.
                    let returned = self.hay[start..end].ends_with(b"\r")
                        && matches!(self.hay.get(end), None | Some(b'\n'));
                    if returned && end - start > 1 {
                        end -= 1;
                    }
                    return Some((start, end));
                }
                self.at = *next;
                self.line = None;
            }
            if !self.step() {
                return None;
            }
        }
    }
}

/// Whether the expression asks for a `\r` by name: `\r$` is how somebody
/// looks for Windows line ends, which are otherwise no part of a line.
fn names_a_return(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Literal(literal) => literal.0.contains(&b'\r'),
        HirKind::Repetition(rep) => names_a_return(&rep.sub),
        HirKind::Capture(capture) => names_a_return(&capture.sub),
        HirKind::Concat(parts) | HirKind::Alternation(parts) => parts.iter().any(names_a_return),
        _ => false,
    }
}

/// `hir` with nothing in it that matches a line break, its `$` read as `end`.
fn within_a_line(hir: Hir, end: Look) -> Result<Hir, BadPattern> {
    let every = |parts: Vec<Hir>| -> Result<Vec<Hir>, BadPattern> {
        parts
            .into_iter()
            .map(|part| within_a_line(part, end))
            .collect()
    };
    Ok(match hir.into_kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Look(Look::EndLF) => Hir::look(end),
        HirKind::Look(look) => Hir::look(look),
        HirKind::Literal(literal) if literal.0.contains(&b'\n') => {
            return Err(BadPattern::Regex(
                "an expression is read a line at a time: \\n is in no line".into(),
            ));
        }
        HirKind::Literal(literal) => Hir::literal(literal.0),
        HirKind::Class(Class::Unicode(mut class)) => {
            class.difference(&ClassUnicode::new([ClassUnicodeRange::new('\n', '\n')]));
            Hir::class(Class::Unicode(class))
        }
        HirKind::Class(Class::Bytes(mut class)) => {
            class.difference(&ClassBytes::new([ClassBytesRange::new(b'\n', b'\n')]));
            Hir::class(Class::Bytes(class))
        }
        HirKind::Repetition(mut rep) => {
            rep.sub = Box::new(within_a_line(*rep.sub, end)?);
            Hir::repetition(rep)
        }
        HirKind::Capture(mut capture) => {
            capture.sub = Box::new(within_a_line(*capture.sub, end)?);
            Hir::capture(capture)
        }
        HirKind::Concat(parts) => Hir::concat(every(parts)?),
        HirKind::Alternation(parts) => Hir::alternation(every(parts)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pattern: &str, kind: Kind, hay: &[u8]) -> Vec<(usize, usize)> {
        let regex = LineRegex::new(pattern, false).unwrap();
        regex.finds(kind, hay, false).collect()
    }

    fn text(pattern: &str, hay: &str) -> Vec<String> {
        found(pattern, Kind::Text, hay.as_bytes())
            .into_iter()
            .map(|(a, b)| hay[a..b].to_owned())
            .collect()
    }

    #[test]
    fn a_line_ends_before_either_kind_of_break() {
        assert_eq!(text("foo$", "a foo\r\nfoo b\nfoo\nfoo"), ["foo"; 3]);
        assert_eq!(text("b.*$", "a b c\r\nd"), ["b c"]);
        assert_eq!(text(r"\w+oo$", "a foo\r\nzoo"), ["foo", "zoo"]);
        // The break itself is no blank at the line's end.
        assert_eq!(text(r"\s+$", "a\r\nb \r\n"), [" "]);
        // Asked for by name, it is there.
        assert_eq!(text(r"\r$", "a\r\nb\n"), ["\r"]);
    }

    #[test]
    fn a_find_stays_on_its_line() {
        assert!(text(r"foo\s+bar", "foo\nbar").is_empty());
        assert!(text(r#""[^"]*""#, "x=\"a\nb\"").is_empty());
        assert_eq!(text(r"(?s)a.+", "ab\ncd"), ["ab"]);
        assert!(matches!(
            LineRegex::new(r"foo\nbar", false),
            Err(BadPattern::Regex(_))
        ));
    }

    #[test]
    fn a_byte_order_mark_is_not_the_line() {
        assert_eq!(found("^foo", Kind::Text, b"\xEF\xBB\xBFfoo"), [(3, 6)]);
    }

    #[test]
    fn utf16_is_read_as_the_characters_it_is() {
        let le = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let (little, big): (Vec<u8>, Vec<u8>) = (
            le("\u{FEFF}😀 şehir12\r\nson"),
            be("\u{FEFF}😀 şehir12\r\nson"),
        );
        // The mark, two units of the face and a space, two bytes each.
        assert_eq!(found(r"ŞEHİR\d+$", Kind::Wide(false), &little), []);
        assert_eq!(found(r"şehir\d+$", Kind::Wide(false), &little), [(8, 22)]);
        assert_eq!(found(r"şehir\d+$", Kind::Wide(true), &big), [(8, 22)]);
    }

    #[test]
    fn turkish_text_that_is_not_utf8_is_read_too() {
        let hay = b"bir \xFEehir12 son\n";
        assert_eq!(found(r"şehir\d+", Kind::Text, hay), [(4, 11)]);
        assert_eq!(found(r"\w+12", Kind::Text, hay), [(4, 11)]);
        // UTF-8 with one damaged byte is still read as UTF-8.
        assert_eq!(found(r"şey\d", Kind::Text, b"\xFF \xC5\x9Fey1"), [(2, 7)]);
    }

    /// Asked line by line, an expression answers as over the whole text.
    #[test]
    fn letters_looked_for_first_change_no_answer() {
        let hay = "a_unchecked b_c_unchecked\r\nd_unchecked \r\nnone\n\nx_UNCHECKED\n_unchecked\nz_unchecked";
        for pattern in [
            r"\w+_unchecked",
            r"^\w+_unchecked\b",
            r"[a-z]+_unchecked$",
            r"\w+_[a-z]+_unchecked|\w+_UNCHECKED",
            r"\b\w_unchecked",
            r"\w_unchecked\s*$",
        ] {
            let regex = LineRegex::new(pattern, false).unwrap();
            assert!(regex.inner.is_some(), "{pattern}");
            let all = LineRegex {
                whole: regex.whole.clone(),
                inner: None,
            };
            let one: Vec<_> = regex.finds(Kind::Text, hay.as_bytes(), true).collect();
            let two: Vec<_> = all.finds(Kind::Text, hay.as_bytes(), true).collect();
            assert!(!one.is_empty());
            assert_eq!(one, two, "{pattern}");
        }
        assert!(
            LineRegex::new(r"\A\w+_unchecked", false)
                .unwrap()
                .inner
                .is_none()
        );
    }
}
