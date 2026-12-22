//! A drawing's text: a line of it, or a paragraph with the marks its program
//! writes among the letters.

use super::entity::Entity;
use super::ink::{Ink, Word};
use crate::xform::Xform;

const MOST_LINES: usize = 400;

pub(super) fn draw(e: &Entity, at: &Xform, colour: [u8; 3], ink: &mut Ink) {
    if e.kind == "MTEXT" {
        paragraph(e, at, colour, ink);
    } else if e.kind != "ATTRIB" || e.int(70).unwrap_or(0) & 1 == 0 {
        line(e, &e.plane().then(at), colour, ink);
    }
}

/// `text` from `p` along `turn`, `high` as a capital is.
struct Put<'a> {
    at: &'a Xform,
    turn: f64,
    high: f64,
    colour: [u8; 3],
}

impl Put<'_> {
    fn word(&self, p: (f64, f64), down: f64, anchor: &'static str, text: String, ink: &mut Ink) {
        let (sin, cos) = self.turn.sin_cos();
        // `down` its lines, square to where they run.
        let (x, y) = (p.0 + sin * down, p.1 - cos * down);
        let (ax, ay) = self.at.apply(x, y);
        let (bx, by) = self.at.apply(x + cos * self.high, y + sin * self.high);
        ink.word(Word {
            at: (ax, ay),
            along: (bx - ax, by - ay),
            anchor,
            text,
            colour: self.colour,
        });
    }
}

fn line(e: &Entity, at: &Xform, colour: [u8; 3], ink: &mut Ink) {
    let (Some(p), Some(high)) = (e.point(10), e.num(40)) else {
        return;
    };
    let text = signs(e.text(1).unwrap_or_default());
    if text.trim().is_empty() {
        return;
    }
    let across = e.int(72).unwrap_or(0);
    let up = e.int(if e.kind == "ATTRIB" { 74 } else { 73 }).unwrap_or(0);
    // Set by a second point wherever it is not simply begun at the first.
    let p = match (across, up) {
        (0, 0) => p,
        _ => e.point(11).unwrap_or(p),
    };
    let anchor = match across {
        1 | 4 => "middle",
        2 => "end",
        _ => "start",
    };
    let down = match (across, up) {
        (4, _) | (_, 2) => high / 2.0,
        (_, 3) => high,
        _ => 0.0,
    };
    let put = Put {
        at,
        turn: e.num(50).unwrap_or(0.0).to_radians(),
        high,
        colour,
    };
    put.word(p, down, anchor, text, ink);
}

fn paragraph(e: &Entity, at: &Xform, colour: [u8; 3], ink: &mut Ink) {
    let (Some(p), Some(high)) = (e.point(10), e.num(40)) else {
        return;
    };
    // Long text is kept in pieces, the last apart from the others.
    let whole: String = e
        .pairs
        .iter()
        .filter(|p| p.0 == 3)
        .chain(e.pairs.iter().filter(|p| p.0 == 1))
        .map(|p| p.1)
        .collect();
    let turn = match e.point(11) {
        Some((x, y)) if x != 0.0 || y != 0.0 => y.atan2(x),
        _ => e.num(50).unwrap_or(0.0).to_radians(),
    };
    let lines = wrapped(&plain(&whole), e.num(41).unwrap_or(0.0) / high.max(1e-9));
    let place = e.int(71).unwrap_or(1).clamp(1, 9) - 1;
    let anchor = ["start", "middle", "end"][place as usize % 3];
    let step = high * 5.0 / 3.0 * e.num(44).unwrap_or(1.0);
    let tall = high + step * lines.len().saturating_sub(1) as f64;
    let first = high - tall * f64::from(place / 3) / 2.0;
    let put = Put {
        at,
        turn,
        high,
        colour,
    };
    for (n, text) in lines.into_iter().enumerate() {
        if !text.trim().is_empty() {
            put.word(p, first + step * n as f64, anchor, text, ink);
        }
    }
}

/// Lines no wider than `wide` letters' heights, a letter taken for as wide
/// as most are; 0 is no width.
fn wrapped(text: &str, wide: f64) -> Vec<String> {
    let most = if wide > 0.0 {
        (wide / 0.8).max(4.0) as usize
    } else {
        usize::MAX
    };
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut now = String::new();
        for word in line.split(' ') {
            if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > most {
                out.push(std::mem::take(&mut now));
            } else if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
        }
        out.push(now);
        if out.len() >= MOST_LINES {
            break;
        }
    }
    out
}

/// A paragraph without its marks: fonts, sizes and colours left, a fraction
/// on one line.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        if c != '\\' {
            if !matches!(c, '{' | '}') {
                out.push(c);
            }
            continue;
        }
        let before = rest.clone();
        match rest.next() {
            Some('P' | 'X' | 'N') => out.push('\n'),
            Some('~') => out.push(' '),
            Some(c @ ('\\' | '{' | '}')) => out.push(c),
            Some('L' | 'l' | 'O' | 'o' | 'K' | 'k') => {}
            Some('S') => {
                let part: String = rest.by_ref().take_while(|&c| c != ';').collect();
                out.push_str(&part.replace(['^', '#'], "/").replace("/ ", "/"));
            }
            Some('A' | 'C' | 'c' | 'F' | 'f' | 'H' | 'p' | 'Q' | 'T' | 'W') => {
                rest.by_ref().find(|&c| c == ';');
            }
            // A letter by its number, read with the other signs.
            _ => {
                out.push('\\');
                rest = before;
            }
        }
    }
    signs(&out)
}

/// `%%c` is ⌀, `%%d` a degree, `\U+015F` a letter by its number.
fn signs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let number = rest
            .strip_prefix("\\U+")
            .and_then(|r| r.get(..4))
            .and_then(|h| char::from_u32(u32::from_str_radix(h, 16).ok()?));
        if let Some(letter) = number {
            out.push(letter);
            rest = &rest[7..];
            continue;
        }
        if let Some(sign) = rest.strip_prefix("%%").and_then(|r| r.chars().next()) {
            let (put, len) = match sign.to_ascii_lowercase() {
                'c' => ("⌀", 3),
                'd' => ("°", 3),
                'p' => ("±", 3),
                '%' => ("%", 3),
                'u' | 'o' | 'k' => ("", 3),
                _ => ("%%", 2),
            };
            out.push_str(put);
            rest = &rest[len..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paragraph_loses_its_marks_and_keeps_its_words() {
        assert_eq!(
            plain(r"{\fArial|b0;Kat \H2.5x;1}\PALAN: 12\~m\S2^;"),
            "Kat 1\nALAN: 12 m2/"
        );
        assert_eq!(plain(r"a \\ b \{c\}"), r"a \ b {c}");
        assert_eq!(
            signs(r"%%c20 %%p1 45%%d \U+015Eantiye 50%"),
            "⌀20 ±1 45° Şantiye 50%"
        );
        assert_eq!(wrapped("bir iki üç", 6.0), ["bir iki", "üç"]);
    }
}
