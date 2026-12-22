//! A drawing's colours: the 255 a pen had, or one of its own; made to be
//! seen on white, as most are chosen for black.

/// What an entity says of its colour.
#[derive(Clone, Copy)]
pub(super) enum Hue {
    Own([u8; 3]),
    /// The layer's it is on.
    Layer,
    /// The block's it is in.
    Block,
}

impl Hue {
    pub fn of(whole: Option<[u8; 3]>, number: Option<i32>) -> Hue {
        match (whole, number) {
            (Some(c), _) => Hue::Own(on_white(c)),
            (None, Some(0)) => Hue::Block,
            (None, Some(n @ 1..=255)) => Hue::Own(aci(n)),
            _ => Hue::Layer,
        }
    }

    pub fn over(self, layer: [u8; 3], block: [u8; 3]) -> [u8; 3] {
        match self {
            Hue::Own(c) => c,
            Hue::Layer => layer,
            Hue::Block => block,
        }
    }
}

/// The colour of a pen's number.
pub(super) fn aci(n: i32) -> [u8; 3] {
    on_white(match n {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        8 => [128, 128, 128],
        9 => [192, 192, 192],
        // Twenty-four hues, each at five strengths, full and half pale.
        10..=249 => {
            let hue = f64::from(n / 10 - 1) * 15.0;
            let strength = [1.0, 0.65, 0.5, 0.3, 0.15][(n % 10 / 2) as usize];
            let pale = if n % 2 == 1 { 0.5 } else { 0.0 };
            let part = |shift: f64| {
                let h = (hue + shift).rem_euclid(360.0) / 60.0;
                let full = ((h - 3.0).abs() - 1.0).clamp(0.0, 1.0);
                ((full + (1.0 - full) * pale) * strength * 255.0).round() as u8
            };
            [part(0.0), part(240.0), part(120.0)]
        }
        250..=255 => [(51 + (n - 250) * 41).min(255) as u8; 3],
        _ => [255; 3],
    })
}

/// White is black here, and what is too light to be read is darkened.
fn on_white(c: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = c.map(f64::from);
    let light = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
    if r.min(g).min(b) > 230.0 {
        return [0x1b, 0x1b, 0x1b];
    }
    if light <= 0.6 {
        return c;
    }
    c.map(|v| (f64::from(v) * 0.6 / light).round() as u8)
}
