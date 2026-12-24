//! An affine transform, as SVG's `matrix(a b c d e f)` and EMF's `XFORM`
//! both write one: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Xform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Xform {
    pub const ID: Xform = Xform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// This one first, then `next`.
    pub fn then(&self, next: &Xform) -> Xform {
        Xform {
            a: self.a * next.a + self.b * next.c,
            b: self.a * next.b + self.b * next.d,
            c: self.c * next.a + self.d * next.c,
            d: self.c * next.b + self.d * next.d,
            e: self.e * next.a + self.f * next.c + next.e,
            f: self.e * next.b + self.f * next.d + next.f,
        }
    }

    pub fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// How long a unit along x comes out, and one along y.
    pub fn scale_x(&self) -> f64 {
        self.a.hypot(self.b)
    }

    pub fn scale_y(&self) -> f64 {
        self.c.hypot(self.d)
    }

    /// The scale a length in no particular direction takes: a pen's width.
    pub fn mean_scale(&self) -> f64 {
        self.det().abs().sqrt()
    }

    pub fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}
