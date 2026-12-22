//! A picture of a few layers written by hand, in both forms of the file.

use super::*;

/// The file written so far, and what is to be told where it is.
struct Made {
    b: Vec<u8>,
    far: bool,
}

impl Made {
    fn word(&mut self, v: u32) {
        self.b.extend(v.to_be_bytes());
    }

    fn property(&mut self, kind: u32, words: &[u32]) {
        self.word(kind);
        self.word(words.len() as u32 * 4);
        for &w in words {
            self.word(w);
        }
    }

    fn place(&mut self, v: usize) {
        if self.far {
            self.b.extend((v as u64).to_be_bytes());
        } else {
            self.word(v as u32);
        }
    }

    fn wide(&self) -> usize {
        if self.far { 8 } else { 4 }
    }

    /// The pixels of a layer or a mask, one colour all over; where they are.
    fn pixels(&mut self, (w, h): (u32, u32), colour: &[u8], packed: u8) -> usize {
        let tile = self.b.len();
        let count = (w * h) as usize;
        for &part in colour {
            match packed {
                1 if count <= 127 => self.b.extend([count as u8 - 1, part]),
                1 => self.b.extend([127, (count >> 8) as u8, count as u8, part]),
                _ => {}
            }
        }
        if packed == 0 {
            for _ in 0..count {
                self.b.extend(colour);
            }
        }
        let level = self.b.len();
        self.word(w);
        self.word(h);
        self.place(tile);
        self.place(0);
        let set = self.b.len();
        self.word(w);
        self.word(h);
        self.word(colour.len() as u32);
        self.place(level);
        self.place(0);
        set
    }
}

struct One {
    colour: [u8; 4],
    size: (u32, u32),
    at: (i32, i32),
    more: Vec<(u32, Vec<u32>)>,
    mask: Option<u8>,
}

fn one(colour: [u8; 4], size: (u32, u32), at: (i32, i32)) -> One {
    One {
        colour,
        size,
        at,
        more: Vec::new(),
        mask: None,
    }
}

/// An 8 by 4 picture of `layers`, the first on top.
fn made(far: bool, packed: u8, layers: &[One]) -> Vec<u8> {
    let version = if far { "v011" } else { "file" };
    let mut m = Made {
        b: format!("gimp xcf {version}\0").into_bytes(),
        far,
    };
    m.word(8);
    m.word(4);
    m.word(0);
    if far {
        m.word(150);
    }
    m.word(17);
    m.word(1);
    m.b.push(packed);
    m.property(0, &[]);
    let table = m.b.len();
    m.b.resize(table + (layers.len() + 2) * m.wide(), 0);
    for (n, l) in layers.iter().enumerate() {
        let pixels = m.pixels(l.size, &l.colour, packed);
        let mask = l.mask.map_or(0, |v| {
            let set = m.pixels(l.size, &[v], packed);
            let at = m.b.len();
            m.word(l.size.0);
            m.word(l.size.1);
            m.word(2);
            m.b.extend(b"m\0");
            m.property(0, &[]);
            m.place(set);
            at
        });
        let at = m.b.len();
        m.word(l.size.0);
        m.word(l.size.1);
        m.word(1);
        m.word(5);
        m.b.extend(b"kat \0");
        m.property(15, &[l.at.0 as u32, l.at.1 as u32]);
        if l.mask.is_some() {
            m.property(11, &[1]);
        }
        for (kind, words) in &l.more {
            m.property(*kind, words);
        }
        m.property(0, &[]);
        m.place(pixels);
        m.place(mask);
        let wide = m.wide();
        let to = table + n * wide;
        let bytes = (at as u64).to_be_bytes();
        m.b[to..to + wide].copy_from_slice(&bytes[8 - wide..]);
    }
    m.b
}

fn pixel(b: &[u8], x: u32, y: u32) -> [u8; 4] {
    draw(b, 64).unwrap().to_rgba8()[(x, y)].0
}

#[test]
fn layers_lie_where_they_are_put_the_first_on_top() {
    for (far, packed) in [(false, 0), (false, 1), (true, 1)] {
        let b = made(
            far,
            packed,
            &[
                one([255, 0, 0, 255], (4, 4), (-2, 0)),
                one([0, 0, 255, 255], (8, 4), (0, 0)),
            ],
        );
        assert_eq!(pixel(&b, 1, 3), [255, 0, 0, 255], "{far} {packed}");
        assert_eq!(pixel(&b, 2, 0), [0, 0, 255, 255], "{far} {packed}");
    }
}

#[test]
fn strength_mask_and_blending_are_counted() {
    let under = || one([200, 100, 50, 255], (8, 4), (0, 0));
    let mut half = one([0, 0, 0, 255], (8, 4), (0, 0));
    half.more.push((6, vec![128]));
    let [r, ..] = pixel(&made(false, 1, &[half, under()]), 0, 0);
    assert!((99..=101).contains(&r), "{r}");

    let mut hidden = one([0, 0, 0, 255], (8, 4), (0, 0));
    hidden.more.push((8, vec![0]));
    assert_eq!(pixel(&made(false, 1, &[hidden, under()]), 0, 0)[0], 200);

    let mut masked = one([0, 0, 0, 255], (8, 4), (0, 0));
    masked.mask = Some(0);
    assert_eq!(pixel(&made(false, 1, &[masked, under()]), 0, 0)[0], 200);

    let mut times = one([128, 128, 128, 255], (8, 4), (0, 0));
    times.more.push((7, vec![30]));
    assert_eq!(
        pixel(&made(true, 1, &[times, under()]), 0, 0),
        [100, 50, 25, 255]
    );
}

#[test]
fn what_is_in_a_hidden_folder_is_not_seen() {
    let mut folder = one([0, 255, 0, 255], (8, 4), (0, 0));
    folder.more.extend([(29, vec![]), (8, vec![0])]);
    let mut inside = one([255, 0, 0, 255], (8, 4), (0, 0));
    inside.more.push((30, vec![0, 0]));
    let b = made(
        false,
        1,
        &[folder, inside, one([0, 0, 9, 255], (8, 4), (0, 0))],
    );
    assert_eq!(pixel(&b, 0, 0), [0, 0, 9, 255]);
}

#[test]
fn a_large_one_is_made_small_and_a_cut_one_refused() {
    let b = made(false, 1, &[one([10, 20, 30, 255], (8, 4), (0, 0))]);
    let p = draw(&b, 4).unwrap().to_rgba8();
    assert_eq!((p.dimensions(), p[(3, 1)].0), ((4, 2), [10, 20, 30, 255]));
    assert!(draw(&b[..40], 64).is_none());
}
