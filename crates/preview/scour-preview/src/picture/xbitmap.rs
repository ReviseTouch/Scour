//! X11's pictures, which are C source: a bitmap (`.xbm`), a bit a pixel
//! in an array of bytes, and a pixmap (`.xpm`), a colour table and a row of
//! characters a line. Text files that a text preview showed as their code;
//! drawn, they are the icon they are.

use image::{DynamicImage, RgbaImage};

/// The most pixels either draws.
const MOST_PIXELS: usize = 1 << 24;

pub(super) fn is_xbm(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head);
    text.contains("#define") && text.contains("_width") && text.contains("_bits")
}

pub(super) fn is_xpm(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(256)]);
    text.contains("/* XPM */") || text.starts_with("! XPM2")
}

/// The number after `name` in a `#define` line.
fn defined(text: &str, name: &str) -> Option<usize> {
    text.lines()
        .filter(|l| l.trim_start().starts_with("#define"))
        .find_map(|l| {
            let mut words = l.split_whitespace().skip(1);
            let key = words.next()?;
            (key == name || key.ends_with(&format!("_{name}")))
                .then(|| words.next()?.parse().ok())?
        })
}

/// A bitmap: ink where a bit is set, paper where it is not, the lowest bit
/// leftmost. X10's, in shorts, read the same way two bytes at a time.
pub(super) fn xbm(bytes: &[u8]) -> Option<DynamicImage> {
    let text = std::str::from_utf8(bytes).ok()?;
    let w = defined(text, "width")?;
    let h = defined(text, "height")?;
    if w == 0 || h == 0 || w * h > MOST_PIXELS {
        return None;
    }
    let open = text.find('{')?;
    let close = text[open..].find('}')? + open;
    let short = text[..open].contains("short");
    let mut bits = Vec::new();
    for v in text[open + 1..close].split(',') {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        let n = if let Some(hex) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            v.parse().ok()?
        };
        if short {
            bits.push((n & 0xff) as u8);
            bits.push((n >> 8) as u8);
        } else {
            bits.push(n as u8);
        }
    }
    let row = if short {
        w.div_ceil(16) * 2
    } else {
        w.div_ceil(8)
    };
    let mut img = RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([255, 255, 255, 255]));
    for y in 0..h {
        for x in 0..w {
            let byte = bits.get(y * row + x / 8).copied().unwrap_or(0);
            if byte & (1 << (x % 8)) != 0 {
                img.put_pixel(x as u32, y as u32, image::Rgba([0, 0, 0, 255]));
            }
        }
    }
    Some(DynamicImage::ImageRgba8(img))
}

/// The quoted strings of a C source, in order, comments left out; or an
/// XPM2 file's lines.
fn strings(text: &str) -> Vec<String> {
    if let Some(rest) = text.strip_prefix("! XPM2") {
        return rest.lines().skip(1).map(str::to_owned).collect();
    }
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '/' if text[i..].starts_with("/*") => {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(text.len(), |e| i + 2 + e + 2);
                while chars.peek().is_some_and(|&(j, _)| j < end) {
                    chars.next();
                }
            }
            '"' => {
                let mut s = String::new();
                while let Some((_, c)) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => {
                            if let Some((_, e)) = chars.next() {
                                s.push(e);
                            }
                        }
                        c => s.push(c),
                    }
                }
                out.push(s);
            }
            _ => {}
        }
    }
    out
}

/// A pixmap: its size, its colours by the characters that stand for them,
/// and its rows.
pub(super) fn xpm(bytes: &[u8]) -> Option<DynamicImage> {
    let text = String::from_utf8_lossy(bytes);
    let lines = strings(&text);
    let mut head = lines.first()?.split_whitespace().map(str::parse::<usize>);
    let (w, h, n, cpp) = (
        head.next()?.ok()?,
        head.next()?.ok()?,
        head.next()?.ok()?,
        head.next()?.ok()?,
    );
    if w == 0 || h == 0 || w * h > MOST_PIXELS || cpp == 0 || cpp > 8 || n > 1 << 20 {
        return None;
    }
    let mut table = std::collections::HashMap::with_capacity(n);
    for line in lines.get(1..1 + n)? {
        let key: String = line.chars().take(cpp).collect();
        let rest: String = line.chars().skip(cpp).collect();
        table.insert(key, colour_of(&rest).unwrap_or([0, 0, 0, 255]));
    }
    let mut img = RgbaImage::new(w as u32, h as u32);
    for (y, row) in lines.get(1 + n..1 + n + h)?.iter().enumerate() {
        let chars: Vec<char> = row.chars().collect();
        for x in 0..w {
            let Some(key) = chars.get(x * cpp..x * cpp + cpp) else {
                break;
            };
            let key: String = key.iter().collect();
            let c = table.get(&key).copied().unwrap_or([0, 0, 0, 0]);
            img.put_pixel(x as u32, y as u32, image::Rgba(c));
        }
    }
    Some(DynamicImage::ImageRgba8(img))
}

/// The colour a pixmap's table gives a character: its colour key's,
/// else its grey's, else its mono's.
fn colour_of(spec: &str) -> Option<[u8; 4]> {
    let words: Vec<&str> = spec.split_whitespace().collect();
    let value = |key: &str| {
        let at = words.iter().position(|w| *w == key)?;
        // A colour's name may be words: `c light grey`.
        let end = words[at + 1..]
            .iter()
            .position(|w| matches!(*w, "c" | "g" | "g4" | "m" | "s"))
            .map_or(words.len(), |e| at + 1 + e);
        Some(words[at + 1..end].join(" "))
    };
    let v = value("c")
        .or_else(|| value("g"))
        .or_else(|| value("g4"))
        .or_else(|| value("m"))?;
    named(&v)
}

fn named(v: &str) -> Option<[u8; 4]> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
        return Some([0, 0, 0, 0]);
    }
    if let Some(hex) = v.strip_prefix('#') {
        let digits = hex.len() / 3;
        if !(1..=4).contains(&digits) || hex.len() % 3 != 0 {
            return None;
        }
        let part = |k: usize| {
            let d = u32::from_str_radix(&hex[k * digits..(k + 1) * digits], 16).ok()?;
            let most = (1u32 << (4 * digits)) - 1;
            Some((d * 255 / most) as u8)
        };
        return Some([part(0)?, part(1)?, part(2)?, 255]);
    }
    let lower = v.to_ascii_lowercase().replace(' ', "");
    if let Some(n) = lower
        .strip_prefix("gray")
        .or_else(|| lower.strip_prefix("grey"))
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|&n| n <= 100)
    {
        let g = (n * 255 / 100) as u8;
        return Some([g, g, g, 255]);
    }
    let rgb = match lower.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        "gray" | "grey" => [190, 190, 190],
        "lightgray" | "lightgrey" => [211, 211, 211],
        "darkgray" | "darkgrey" => [169, 169, 169],
        "orange" => [255, 165, 0],
        "brown" => [165, 42, 42],
        "navy" | "navyblue" => [0, 0, 128],
        "maroon" => [176, 48, 96],
        "purple" => [160, 32, 240],
        "pink" => [255, 192, 203],
        "gold" => [255, 215, 0],
        "darkgreen" => [0, 100, 0],
        "darkred" => [139, 0, 0],
        "darkblue" => [0, 0, 139],
        "lightblue" => [173, 216, 230],
        "lightyellow" => [255, 255, 224],
        "beige" => [245, 245, 220],
        "tan" => [210, 180, 140],
        "silver" => [192, 192, 192],
        "steelblue" => [70, 130, 180],
        "forestgreen" => [34, 139, 34],
        "dimgray" | "dimgrey" => [105, 105, 105],
        "gainsboro" => [220, 220, 220],
        "whitesmoke" => [245, 245, 245],
        "background" => [255, 255, 255],
        "foreground" => [0, 0, 0],
        _ => return None,
    };
    Some([rgb[0], rgb[1], rgb[2], 255])
}
