//! A Photoshop file's flattened picture.
//!
//! A PSD, and the PSB that holds larger documents, keeps after its layers the
//! whole document flattened into one image: the composite Photoshop writes so
//! that other programs can show the file. That is what is read here, and the
//! layers are passed over unread.
//!
//! It is read as it is scaled down, a channel at a time: each pixel shown is
//! the average of a box of the file's pixels, and a box is sampled four rows
//! and four columns across, however large it is. A 285 MB file costs the
//! picture it becomes and a row, not its size.
//!
//! Where the composite is not read — ZIP-compressed, a colour mode not drawn
//! here — [`thumbnail`] gives the small JPEG Photoshop keeps among the
//! file's resources, for the caller to decode.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

#[cfg(test)]
mod tests;

/// RGBA, eight bits a component, rows top to bottom; opaque unless the
/// document has a transparency of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The small JPEG among a file's resources, about 160 pixels on its longer side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub jpeg: Vec<u8>,
    /// Photoshop 4 wrote it blue first: red and blue are to be swapped.
    pub bgr: bool,
}

#[derive(Debug)]
pub enum Error {
    /// Not a Photoshop file.
    NotPsd,
    /// A Photoshop file whose composite is not drawn here, named in a word.
    Unsupported(&'static str),
    /// A length or a count that the file cannot hold.
    Malformed(&'static str),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotPsd => f.write_str("not a Photoshop file"),
            Error::Unsupported(what) => write!(f, "not drawn: {what}"),
            Error::Malformed(what) => write!(f, "malformed: {what}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            Error::Malformed("the file ends early")
        } else {
            Error::Io(e)
        }
    }
}

/// The composite, no more than `side` pixels on its longer side.
pub fn composite<R: Read + Seek>(mut r: R, side: u32) -> Result<Picture, Error> {
    let h = header(&mut r)?;
    let mode = Mode::of(&h)?;
    // The colour mode data: the palette of an indexed picture, else passed over.
    let len = section(&mut r, false)?;
    let mode = match mode {
        Mode::Indexed(_) => {
            if len < 768 {
                return Err(Error::Malformed("palette"));
            }
            let mut pal = [0u8; 768];
            r.read_exact(&mut pal)?;
            skip(&mut r, len - 768)?;
            Mode::Indexed(Box::new(pal))
        }
        m => {
            skip(&mut r, len)?;
            m
        }
    };
    // The resources, then the layers: unread but for their count, whose
    // sign says the first alpha channel is the composite's transparency.
    let len = section(&mut r, false)?;
    skip(&mut r, len)?;
    let len = section(&mut r, h.big)?;
    let wide = if h.big { 8 } else { 4 };
    let mut clear = false;
    let mut read = 0;
    if len >= wide + 2 {
        let info = section(&mut r, h.big)?;
        read = wide;
        if info >= 2 {
            let mut count = [0u8; 2];
            r.read_exact(&mut count)?;
            read += 2;
            clear = i16::from_be_bytes(count) < 0;
        }
    }
    skip(&mut r, len - read)?;
    let mut word = [0u8; 2];
    r.read_exact(&mut word)?;
    let packed = match u16::from_be_bytes(word) {
        0 => false,
        1 => true,
        2 | 3 => return Err(Error::Unsupported("ZIP-compressed composite")),
        _ => return Err(Error::Malformed("compression")),
    };
    let grid = Grid::new(h.width, h.height, side);
    let colours = mode.channels();
    if usize::from(h.channels) < colours {
        return Err(Error::Malformed("too few channels"));
    }
    let clear = clear && usize::from(h.channels) > colours;
    let need = colours + usize::from(clear);
    let row_bytes = (h.width as usize * usize::from(h.depth)).div_ceil(8);
    let counts = if packed {
        let wide = if h.big { 4 } else { 2 };
        let mut counts = vec![0u32; need * h.height as usize];
        let mut buf = vec![0u8; counts.len() * wide];
        r.read_exact(&mut buf)?;
        for (c, b) in counts.iter_mut().zip(buf.chunks_exact(wide)) {
            *c = if h.big {
                u32::from_be_bytes([b[0], b[1], b[2], b[3]])
            } else {
                u32::from(u16::from_be_bytes([b[0], b[1]]))
            };
        }
        let rest = (usize::from(h.channels) - need) as u64 * u64::from(h.height) * wide as u64;
        skip(&mut r, rest)?;
        Some(counts)
    } else {
        None
    };

    let mut row = vec![0u8; row_bytes];
    let mut packed_row = Vec::new();
    // Indexed is one channel drawn as three: its sums are the palette's.
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(need.max(4));
    for c in 0..need {
        let indexed = c < colours && matches!(mode, Mode::Indexed(_));
        let mut sums = vec![vec![0u32; grid.ow * grid.oh]; if indexed { 3 } else { 1 }];
        for y in 0..h.height as usize {
            let used = grid.row_used(y);
            match &counts {
                Some(counts) => {
                    let n = counts[c * h.height as usize + y] as usize;
                    // PackBits holds at most 128 bytes in two: a shorter row
                    // is not this row, and a longer one more than twice over
                    // is not either.
                    if n * 64 < row_bytes || n > row_bytes * 2 + 16 {
                        return Err(Error::Malformed("row length"));
                    }
                    if !used {
                        r.seek_relative(n as i64)?;
                        continue;
                    }
                    packed_row.resize(n, 0);
                    r.read_exact(&mut packed_row)?;
                    unpack(&packed_row, &mut row);
                }
                None => {
                    if !used {
                        r.seek_relative(row_bytes as i64)?;
                        continue;
                    }
                    r.read_exact(&mut row)?;
                }
            }
            let oy = grid.ys[y] as usize * grid.ow;
            let mut x = 0;
            while x < h.width as usize {
                let at = oy + grid.xs[x] as usize;
                let v = sample(&row, x, h.depth);
                match &mode {
                    Mode::Indexed(pal) if indexed => {
                        let i = usize::from(v);
                        sums[0][at] += u32::from(pal[i]);
                        sums[1][at] += u32::from(pal[256 + i]);
                        sums[2][at] += u32::from(pal[512 + i]);
                    }
                    _ => sums[0][at] += u32::from(v),
                }
                x += grid.step_x;
            }
        }
        for s in sums {
            planes.push(grid.average(&s));
        }
    }
    let alpha = clear.then(|| planes.pop()).flatten();
    let mut rgba = mode.to_rgba(&planes, grid.ow * grid.oh);
    if let Some(alpha) = alpha {
        for (px, a) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
            px[3] = a;
        }
    }
    Ok(Picture {
        width: grid.ow as u32,
        height: grid.oh as u32,
        rgba,
    })
}

/// The JPEG thumbnail among the resources, if the file keeps one.
pub fn thumbnail<R: Read + Seek>(mut r: R) -> Result<Option<Thumbnail>, Error> {
    header(&mut r)?;
    let len = section(&mut r, false)?;
    skip(&mut r, len)?;
    let mut left = section(&mut r, false)?;
    while left >= 12 {
        let mut head = [0u8; 7];
        r.read_exact(&mut head)?;
        if !matches!(&head[..4], b"8BIM" | b"MeSa" | b"AgHg" | b"PHUT" | b"DCSR") {
            return Err(Error::Malformed("resource"));
        }
        let id = u16::from_be_bytes([head[4], head[5]]);
        // A Pascal name, its length byte included, padded to even.
        let name = (1 + u64::from(head[6])).next_multiple_of(2);
        skip(&mut r, name - 1)?;
        let mut word = [0u8; 4];
        r.read_exact(&mut word)?;
        let size = u64::from(u32::from_be_bytes(word));
        let padded = size.next_multiple_of(2);
        let used = 6 + name + 4 + padded;
        if used > left {
            return Err(Error::Malformed("resource length"));
        }
        left -= used;
        if (id == 1036 || id == 1033) && (28..=8 << 20).contains(&size) {
            let mut data = vec![0u8; size as usize];
            r.read_exact(&mut data)?;
            // Its own header: kJpegRGB is format 1.
            if u32::from_be_bytes([data[0], data[1], data[2], data[3]]) == 1 {
                return Ok(Some(Thumbnail {
                    jpeg: data.split_off(28),
                    bgr: id == 1033,
                }));
            }
            skip(&mut r, padded - size)?;
        } else {
            skip(&mut r, padded)?;
        }
    }
    Ok(None)
}

struct Header {
    big: bool,
    channels: u16,
    height: u32,
    width: u32,
    depth: u16,
    mode: u16,
}

fn header<R: Read>(r: &mut R) -> Result<Header, Error> {
    let mut b = [0u8; 26];
    r.read_exact(&mut b).map_err(|_| Error::NotPsd)?;
    if &b[..4] != b"8BPS" {
        return Err(Error::NotPsd);
    }
    let be16 = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
    let be32 = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let big = match be16(4) {
        1 => false,
        2 => true,
        _ => return Err(Error::Unsupported("version")),
    };
    let h = Header {
        big,
        channels: be16(12),
        height: be32(14),
        width: be32(18),
        depth: be16(22),
        mode: be16(24),
    };
    // The format's own limits: 30,000 a side, 300,000 for a PSB.
    let most = if big { 300_000 } else { 30_000 };
    if !(1..=56).contains(&h.channels)
        || !(1..=most).contains(&h.width)
        || !(1..=most).contains(&h.height)
    {
        return Err(Error::Malformed("header"));
    }
    Ok(h)
}

/// A section's length, eight bytes wide for a PSB's layers.
fn section<R: Read>(r: &mut R, wide: bool) -> Result<u64, Error> {
    if wide {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        Ok(u64::from_be_bytes(b))
    } else {
        let mut b = [0u8; 4];
        r.read_exact(&mut b)?;
        Ok(u64::from(u32::from_be_bytes(b)))
    }
}

fn skip<R: Seek>(r: &mut R, n: u64) -> Result<(), Error> {
    let n = i64::try_from(n).map_err(|_| Error::Malformed("length"))?;
    r.seek(SeekFrom::Current(n))?;
    Ok(())
}

/// How the channels make a colour, and how many of them the composite uses.
enum Mode {
    /// One bit a pixel, set for black.
    Bitmap,
    /// Grey, and a duotone drawn as its first ink.
    Gray,
    Indexed(Box<[u8; 768]>),
    Rgb,
    /// Stored inverted: 255 is no ink.
    Cmyk,
    Lab,
}

impl Mode {
    fn of(h: &Header) -> Result<Mode, Error> {
        let mode = match h.mode {
            0 => Mode::Bitmap,
            1 | 8 => Mode::Gray,
            2 => Mode::Indexed(Box::new([0; 768])),
            3 => Mode::Rgb,
            4 => Mode::Cmyk,
            9 => Mode::Lab,
            7 => return Err(Error::Unsupported("multichannel")),
            _ => return Err(Error::Malformed("colour mode")),
        };
        let fits = match mode {
            Mode::Bitmap => h.depth == 1,
            Mode::Indexed(_) => h.depth == 8,
            _ => matches!(h.depth, 8 | 16 | 32),
        };
        if !fits {
            return Err(Error::Malformed("depth"));
        }
        Ok(mode)
    }

    fn channels(&self) -> usize {
        match self {
            Mode::Bitmap | Mode::Gray | Mode::Indexed(_) => 1,
            Mode::Rgb | Mode::Lab => 3,
            Mode::Cmyk => 4,
        }
    }

    fn to_rgba(&self, planes: &[Vec<u8>], n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n * 4);
        for i in 0..n {
            let [r, g, b] = match self {
                Mode::Bitmap | Mode::Gray => [planes[0][i]; 3],
                Mode::Indexed(_) | Mode::Rgb => [planes[0][i], planes[1][i], planes[2][i]],
                Mode::Cmyk => {
                    let k = u32::from(planes[3][i]);
                    let ink = |c: u8| (u32::from(c) * k / 255) as u8;
                    [ink(planes[0][i]), ink(planes[1][i]), ink(planes[2][i])]
                }
                Mode::Lab => lab(planes[0][i], planes[1][i], planes[2][i]),
            };
            out.extend_from_slice(&[r, g, b, 255]);
        }
        out
    }
}

/// Where each pixel of the file goes in the picture, and which are read.
struct Grid {
    ow: usize,
    oh: usize,
    xs: Vec<u32>,
    ys: Vec<u32>,
    step_x: usize,
    step_y: usize,
    /// How many pixels read fall in each column and row of the picture.
    col_n: Vec<u32>,
    row_n: Vec<u32>,
}

impl Grid {
    fn new(w: u32, h: u32, side: u32) -> Grid {
        let side = u64::from(side.max(1));
        let (w, h) = (u64::from(w), u64::from(h));
        let long = w.max(h);
        let (ow, oh) = if long <= side {
            (w, h)
        } else {
            (
                ((w * side + long / 2) / long).max(1),
                ((h * side + long / 2) / long).max(1),
            )
        };
        // Four rows and four columns of a box, however large the box.
        let step_x = ((w / ow) / 4).max(1) as usize;
        let step_y = ((h / oh) / 4).max(1) as usize;
        let xs: Vec<u32> = (0..w).map(|x| (x * ow / w) as u32).collect();
        let ys: Vec<u32> = (0..h).map(|y| (y * oh / h) as u32).collect();
        let mut col_n = vec![0u32; ow as usize];
        for x in (0..w as usize).step_by(step_x) {
            col_n[xs[x] as usize] += 1;
        }
        let mut row_n = vec![0u32; oh as usize];
        for y in (0..h as usize).step_by(step_y) {
            row_n[ys[y] as usize] += 1;
        }
        Grid {
            ow: ow as usize,
            oh: oh as usize,
            xs,
            ys,
            step_x,
            step_y,
            col_n,
            row_n,
        }
    }

    fn row_used(&self, y: usize) -> bool {
        y.is_multiple_of(self.step_y)
    }

    fn average(&self, sums: &[u32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(sums.len());
        for (oy, row) in sums.chunks_exact(self.ow).enumerate() {
            for (ox, &s) in row.iter().enumerate() {
                let n = (self.col_n[ox] * self.row_n[oy]).max(1);
                out.push(((s + n / 2) / n).min(255) as u8);
            }
        }
        out
    }
}

/// One channel's value at column `x` of a row, as eight bits.
fn sample(row: &[u8], x: usize, depth: u16) -> u8 {
    match depth {
        1 => {
            if (row[x >> 3] >> (7 - (x & 7))) & 1 == 1 {
                0
            } else {
                255
            }
        }
        8 => row[x],
        // Big-endian: the high byte first.
        16 => row[x * 2],
        _ => {
            let f =
                f32::from_be_bytes([row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]]);
            // Linear light, as Photoshop keeps 32 bits.
            let f = if f.is_nan() { 0.0 } else { f.clamp(0.0, 1.0) };
            (f.powf(1.0 / 2.2) * 255.0 + 0.5) as u8
        }
    }
}

/// PackBits into `dst`, and what it does not reach left at nought.
fn unpack(src: &[u8], dst: &mut [u8]) {
    let (mut i, mut o) = (0, 0);
    while i < src.len() && o < dst.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let k = (n as usize + 1).min(src.len() - i).min(dst.len() - o);
            dst[o..o + k].copy_from_slice(&src[i..i + k]);
            i += k;
            o += k;
        } else if n != -128 {
            let Some(&b) = src.get(i) else { break };
            i += 1;
            let k = (1 - isize::from(n)) as usize;
            let k = k.min(dst.len() - o);
            dst[o..o + k].fill(b);
            o += k;
        }
    }
    dst[o..].fill(0);
}

/// CIE L*a*b*, as Photoshop keeps it in eight bits, to sRGB under D65.
fn lab(l: u8, a: u8, b: u8) -> [u8; 3] {
    let l = f32::from(l) * 100.0 / 255.0;
    let a = f32::from(a) - 128.0;
    let b = f32::from(b) - 128.0;
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let inv = |t: f32| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (0.950_47 * inv(fx), inv(fy), 1.088_83 * inv(fz));
    let lin = [
        3.240_6 * x - 1.537_2 * y - 0.498_6 * z,
        -0.968_9 * x + 1.875_8 * y + 0.041_5 * z,
        0.055_7 * x - 0.204_0 * y + 1.057_0 * z,
    ];
    lin.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0 + 0.5) as u8
    })
}
