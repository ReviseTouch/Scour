//! Pixels made off the drawing thread, as Slint takes them: it wraps a
//! [`slint::SharedPixelBuffer`] on the UI thread without copying or decoding.

use scour_show::File;
use scour_show::picture::{self, Pixels};
use scour_show::thumbs::sysicon::SystemIcon;
use std::path::Path;

pub type RgbaBuf = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

/// A picture from the door that shows files, in a Slint buffer.
pub fn of(p: Pixels) -> Option<RgbaBuf> {
    buffer(p.width, p.height, &p.rgba)
}

/// Only as many bytes as the size says.
fn buffer(width: u32, height: u32, rgba: &[u8]) -> Option<RgbaBuf> {
    let bytes = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (bytes > 0 && rgba.len() == bytes).then(|| RgbaBuf::clone_from_slice(rgba, width, height))
}

/// An icon of the desktop's own, a vector one kept as one.
pub fn icon(of: SystemIcon) -> Option<slint::Image> {
    let drawn = match of {
        SystemIcon::Svg(bytes) => return slint::Image::load_from_svg_data(&bytes).ok(),
        SystemIcon::Png(bytes) => self::of(picture::from_png(&bytes)?),
        SystemIcon::Rgba {
            width,
            height,
            rgba,
        } => buffer(width, height, &rgba),
    };
    drawn.map(slint::Image::from_rgba8)
}

/// A listed file, to that door. `path` is where its bytes are.
pub fn file<'a>(listed: &'a str, path: &'a Path) -> File<'a> {
    File {
        name: listed,
        path,
        member: scour_core::path::split_archive_member(listed).is_some(),
        video: is_video(listed),
    }
}

/// Its name is a video's.
pub fn is_video(listed: &str) -> bool {
    let leaf = listed.rsplit(['/', '\\']).next().unwrap_or(listed);
    scour_core::kind_of(false, leaf, 0) == scour_core::Kind::Video
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_the_wrong_length_is_none() {
        let of = |width, height, bytes| {
            super::of(Pixels {
                width,
                height,
                rgba: vec![0; bytes],
            })
        };
        assert!(of(0, 2, 0).is_none());
        assert!(of(2, 2, 12).is_none());
        let ok = of(2, 1, 8).expect("2 × 1");
        assert_eq!((ok.width(), ok.height()), (2, 1));
    }
}
