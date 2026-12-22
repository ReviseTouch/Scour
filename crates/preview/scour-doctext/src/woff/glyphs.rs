//! A font's shapes as WOFF 2 writes them — the same numbers in seven streams
//! apart, each like with like — written as a font has them. What tells a
//! shape how to fit a screen's grid is left out: nothing here follows it.

use crate::ends::{Ends, Order::Big};

pub(super) struct Shapes {
    pub glyf: Vec<u8>,
    pub loca: Vec<u8>,
    /// How far right of nothing each begins.
    pub left: Vec<i16>,
}

/// A stream read from its start.
struct Stream<'a>(&'a [u8]);

impl<'a> Stream<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (out, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(out)
    }

    fn byte(&mut self) -> Option<i32> {
        Some(i32::from(self.take(1)?[0]))
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }

    /// A number that is mostly small: a byte, or two or three.
    fn small(&mut self) -> Option<usize> {
        Some(match self.byte()? as usize {
            253 => usize::from(self.u16()?),
            254 => self.byte()? as usize + 506,
            255 => self.byte()? as usize + 253,
            n => n,
        })
    }
}

/// The way to the next point, in one to four bytes by what its flag says.
fn step(flag: u8, b: &mut Stream) -> Option<(i32, i32)> {
    let f = i32::from(flag & 0x7f);
    let signed = |f: i32, v: i32| if f & 1 != 0 { v } else { -v };
    Some(match f {
        0..10 => (0, signed(f, ((f & 14) << 7) + b.byte()?)),
        10..20 => (signed(f, (((f - 10) & 14) << 7) + b.byte()?), 0),
        20..84 => {
            let (n, c) = (f - 20, b.byte()?);
            (
                signed(f, 1 + (n & 0x30) + (c >> 4)),
                signed(f >> 1, 1 + ((n & 0x0c) << 2) + (c & 15)),
            )
        }
        84..120 => {
            let n = f - 84;
            (
                signed(f, 1 + ((n / 12) << 8) + b.byte()?),
                signed(f >> 1, 1 + (((n % 12) >> 2) << 8) + b.byte()?),
            )
        }
        120..124 => {
            let (c, d, e) = (b.byte()?, b.byte()?, b.byte()?);
            (
                signed(f, (c << 4) + (d >> 4)),
                signed(f >> 1, ((d & 15) << 8) + e),
            )
        }
        _ => (
            signed(f, i32::from(b.u16()?)),
            signed(f >> 1, i32::from(b.u16()?)),
        ),
    })
}

pub(super) fn made(bytes: &[u8]) -> Option<Shapes> {
    let b = Ends::whole(bytes);
    let count = usize::from(b.u16(4, Big)?);
    let mut rest = Stream(bytes.get(36..)?);
    let mut part = |n: u64| Some(Stream(rest.take(b.u32(8 + n * 4, Big)? as usize)?));
    let (mut outlines, mut lengths, mut flags) = (part(0)?, part(1)?, part(2)?);
    let (mut steps, mut composed, mut boxes) = (part(3)?, part(4)?, part(5)?);
    let boxed = boxes.take(count.div_ceil(32) * 4)?;

    let mut out = Shapes {
        glyf: Vec::with_capacity(bytes.len() * 2),
        loca: Vec::with_capacity(count * 4 + 4),
        left: Vec::with_capacity(count),
    };
    for n in 0..count {
        out.loca.extend((out.glyf.len() as u32).to_be_bytes());
        let own_box = boxed[n / 8] >> (7 - n % 8) & 1 == 1;
        let edges = if own_box { Some(boxes.take(8)?) } else { None };
        let left = match outlines.u16()? as i16 {
            0 => 0,
            count @ 1.. => {
                let shape = Shape::read(count, &mut lengths, &mut flags, &mut steps)?;
                shape.write(count, edges, &mut out.glyf)
            }
            _ => {
                let edges = edges?;
                out.glyf.extend([0xff, 0xff]);
                out.glyf.extend(edges);
                compose(&mut composed, &mut steps, &mut out.glyf)?;
                i16::from_be_bytes([edges[0], edges[1]])
            }
        };
        out.left.push(left);
        out.glyf.resize(out.glyf.len().next_multiple_of(4), 0);
    }
    out.loca.extend((out.glyf.len() as u32).to_be_bytes());
    Some(out)
}

#[derive(Default)]
struct Shape {
    ends: Vec<u16>,
    /// Each step, and whether the point is on the line.
    points: Vec<(i32, i32, bool)>,
}

impl Shape {
    fn read(
        count: i16,
        lengths: &mut Stream,
        flags: &mut Stream,
        steps: &mut Stream,
    ) -> Option<Shape> {
        let mut shape = Shape::default();
        let mut total = 0usize;
        for _ in 0..count {
            total += lengths.small()?;
            shape.ends.push(u16::try_from(total.checked_sub(1)?).ok()?);
        }
        for &flag in flags.take(total)? {
            let (x, y) = step(flag, steps)?;
            shape.points.push((x, y, flag & 0x80 == 0));
        }
        // How many bytes of what fits it to a grid, which are elsewhere.
        steps.small()?;
        Some(shape)
    }

    /// Written with every step in two bytes; gives where it begins.
    fn write(&self, count: i16, edges: Option<&[u8]>, out: &mut Vec<u8>) -> i16 {
        out.extend(count.to_be_bytes());
        let (mut x, mut y) = (0i32, 0i32);
        let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
        for p in &self.points {
            (x, y) = (x.wrapping_add(p.0), y.wrapping_add(p.1));
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
        match edges {
            Some(e) => out.extend(e),
            None => {
                for v in [low[0], low[1], high[0], high[1]] {
                    out.extend((v as i16).to_be_bytes());
                }
            }
        }
        for e in &self.ends {
            out.extend(e.to_be_bytes());
        }
        out.extend([0, 0]);
        out.extend(self.points.iter().map(|p| u8::from(p.2)));
        for p in &self.points {
            out.extend((p.0 as i16).to_be_bytes());
        }
        for p in &self.points {
            out.extend((p.1 as i16).to_be_bytes());
        }
        low[0] as i16
    }
}

/// A shape made of others: copied, without what fits it to a grid.
fn compose(composed: &mut Stream, steps: &mut Stream, out: &mut Vec<u8>) -> Option<()> {
    const WIDE: u16 = 0x0001;
    const SCALE: u16 = 0x0008;
    const MORE: u16 = 0x0020;
    const TWO_SCALES: u16 = 0x0040;
    const FOUR: u16 = 0x0080;
    const FITTED: u16 = 0x0100;
    let mut fitted = false;
    loop {
        let flags = composed.u16()?;
        fitted |= flags & FITTED != 0;
        let mut len = if flags & WIDE != 0 { 6 } else { 4 };
        len += match flags {
            f if f & SCALE != 0 => 2,
            f if f & TWO_SCALES != 0 => 4,
            f if f & FOUR != 0 => 8,
            _ => 0,
        };
        out.extend((flags & !FITTED).to_be_bytes());
        out.extend(composed.take(len)?);
        if flags & MORE == 0 {
            break;
        }
    }
    if fitted {
        steps.small()?;
    }
    Some(())
}

/// The table of widths, what each begins at put back where it was left out.
pub(super) fn widths(packed: &[u8], count: usize, left: &[i16]) -> Option<Vec<u8>> {
    let mut b = Stream(packed);
    let flags = b.byte()?;
    let across: Vec<u16> = (0..count).map(|_| b.u16()).collect::<Option<_>>()?;
    let mut out = Vec::with_capacity(left.len() * 4);
    for (n, &from) in left.iter().enumerate() {
        let kept = flags & if n < count { 1 } else { 2 } == 0;
        let from = if kept { b.u16()? } else { from as u16 };
        if let Some(w) = across.get(n) {
            out.extend(w.to_be_bytes());
        }
        out.extend(from.to_be_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_is_written_as_a_font_has_it() {
        // One outline of three points: (10, 0), then 5 left and 9 up, 300 right.
        let mut b = vec![0u8; 36];
        b[5] = 2;
        for (n, len) in [4u8, 1, 3, 1 + 1 + 2 + 1, 0, 4, 0].into_iter().enumerate() {
            b[8 + n * 4 + 3] = len;
        }
        b.extend([0, 1, 0, 0]);
        b.push(3);
        b.extend([11, 20 + 2, 0x80 | (84 + 12 + 1)]);
        b.extend([10, 0x48, 43, 0, 0]);
        b.extend([0; 4]);
        let s = made(&b).unwrap();
        assert_eq!(s.left, [5, 0]);
        let glyph = &s.glyf;
        assert_eq!(glyph[..2], [0, 1]);
        let num = |at: usize| i16::from_be_bytes([glyph[at], glyph[at + 1]]);
        assert_eq!([num(2), num(4), num(6), num(8)], [5, 0, 305, 9]);
        assert_eq!(num(10), 2, "its last point");
        assert_eq!(s.loca.len(), 12);
        assert_eq!(s.loca[4..8], s.loca[8..12], "the second is empty");
    }

    #[test]
    fn small_numbers_have_three_ways() {
        let mut b = Stream(&[9, 253, 1, 0, 254, 1, 255, 1]);
        let read: Vec<usize> = (0..4).map(|_| b.small().unwrap()).collect();
        assert_eq!(read, [9, 256, 507, 254]);
        assert_eq!(b.small(), None);
    }

    #[test]
    fn a_width_table_gets_its_beginnings_back() {
        let packed = [3u8, 1, 0, 2, 0];
        let out = widths(&packed, 2, &[5, -1, 7]).unwrap();
        assert_eq!(out, [1, 0, 0, 5, 2, 0, 255, 255, 0, 7]);
    }
}
