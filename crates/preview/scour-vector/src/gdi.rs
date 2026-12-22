//! The device context a metafile draws through, played onto SVG: where
//! its coordinates land (a mapping mode, a window and a viewport, a world
//! transform), the pen, brush and font chosen, the clip, the path being
//! recorded, and what each drawing call becomes.
//!
//! Every point is turned into the output's units as it is drawn, as GDI
//! turns it into a device's; a text, a picture and a pattern keep a
//! transform of their own.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fmt::Write as _;
use std::rc::Rc;

use crate::dib::Picture;
use crate::svg::{ClipPart, PathData, Svg, color, escape, matrix, num, rule};
use crate::xform::Xform;

pub(crate) type Rgb = [u8; 3];

pub(crate) const BLACK: Rgb = [0, 0, 0];
pub(crate) const WHITE: Rgb = [255, 255, 255];

/// Past this many saved states, a save is not kept.
const MOST_SAVED: usize = 4096;
/// A side no clip reaches past: "everywhere but this rectangle".
const FAR: f64 = 1e7;

#[derive(Debug, Clone)]
pub(crate) struct Pen {
    /// `PS_*`: the dash in the low nibble, the end cap and join above it.
    pub style: u32,
    /// Logical units; 0 for a line a pixel wide.
    pub width: f64,
    pub color: Rgb,
    /// A user style's dashes and gaps, logical units.
    pub dashes: Vec<f64>,
}

impl Pen {
    pub fn solid(color: Rgb) -> Pen {
        Pen {
            style: 0,
            width: 0.0,
            color,
            dashes: Vec::new(),
        }
    }

    pub fn null() -> Pen {
        Pen {
            style: 5,
            ..Pen::solid(BLACK)
        }
    }

    fn is_null(&self) -> bool {
        self.style & 0xF == 5
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Brush {
    Null,
    Solid(Rgb),
    /// `HS_*`, drawn in a colour over the background colour, or over
    /// nothing in transparent mode.
    Hatch(u32, Rgb),
    Pattern(Rc<Picture>),
}

#[derive(Debug, Clone)]
pub(crate) struct Font {
    /// Logical units: below zero the character's height, above it the
    /// cell's, zero a size of the device's choosing.
    pub height: f64,
    /// Tenths of a degree, counter-clockwise.
    pub escapement: f64,
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub charset: u8,
    /// `lfPitchAndFamily`: serif, sans, fixed in its high nibble.
    pub family: u8,
    pub face: String,
}

impl Default for Font {
    fn default() -> Self {
        Font {
            height: 0.0,
            escapement: 0.0,
            weight: 400,
            italic: false,
            underline: false,
            strike: false,
            charset: 0,
            family: 0,
            face: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Object {
    Pen(Pen),
    Brush(Brush),
    Font(Font),
    /// A WMF's region, logical rectangles: left, top, right, bottom.
    Region(Vec<[f64; 4]>),
    /// Colours a `COLORREF` may name by their place.
    Palette(Vec<Rgb>),
    /// A colour space: held a place, drawn with never.
    Other,
}

/// What a metafile's coordinates finally land in.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Space {
    /// EMF's: the reference device's pixels, this many to a millimetre.
    Device { ppmm: (f64, f64) },
    /// WMF's: its window, wherever it is moved, stretched over a frame this
    /// many units across — the placeable header's box or the first window.
    Frame { frame: (f64, f64) },
}

#[derive(Debug, Clone)]
pub(crate) struct Dc {
    pub map_mode: u32,
    pub win_org: (f64, f64),
    pub win_ext: (f64, f64),
    pub vp_org: (f64, f64),
    pub vp_ext: (f64, f64),
    pub world: Xform,
    /// `GM_ADVANCED`: the world transform turns text and arcs too.
    pub advanced: bool,
    pub pen: Pen,
    pub brush: Brush,
    pub font: Font,
    pub text_color: Rgb,
    pub bk_color: Rgb,
    pub bk_opaque: bool,
    pub text_align: u32,
    pub evenodd: bool,
    /// The current position, logical.
    pub cur: (f64, f64),
    pub arc_clockwise: bool,
    pub miter: f64,
    pub clip: Vec<ClipPart>,
    pub clip_version: u64,
}

impl Default for Dc {
    fn default() -> Self {
        Dc {
            map_mode: 1,
            win_org: (0.0, 0.0),
            win_ext: (1.0, 1.0),
            vp_org: (0.0, 0.0),
            vp_ext: (1.0, 1.0),
            world: Xform::ID,
            advanced: false,
            pen: Pen::solid(BLACK),
            brush: Brush::Solid(WHITE),
            font: Font::default(),
            text_color: BLACK,
            bk_color: WHITE,
            bk_opaque: true,
            text_align: 0,
            evenodd: true,
            cur: (0.0, 0.0),
            arc_clockwise: false,
            miter: 10.0,
            clip: Vec::new(),
            clip_version: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arc {
    Open,
    OpenTo,
    Chord,
    Pie,
}

#[derive(Debug)]
pub(crate) struct Player {
    pub dc: Dc,
    saved: Vec<Dc>,
    pub objects: Vec<Option<Object>>,
    pub svg: Svg,
    space: Space,
    /// The thinnest line drawn, in the output's units: a pixel of the
    /// reference device, or of a 96-dpi screen over a WMF's frame.
    pub hair: f64,
    /// The path being recorded, between `BeginPath` and `EndPath`.
    recording: Option<PathData>,
    /// The path `EndPath` closed, for a fill, a stroke or a clip.
    done: Option<PathData>,
    versions: u64,
    hatches: HashMap<(u32, Rgb, Option<Rgb>), u32>,
    patterns: HashMap<*const Picture, u32>,
    /// The palette selected, and where it lies in the object table.
    pub palette: Vec<Rgb>,
    palette_slot: Option<usize>,
}

impl Player {
    pub fn new(space: Space, hair: f64) -> Player {
        Player {
            dc: Dc::default(),
            saved: Vec::new(),
            objects: Vec::new(),
            svg: Svg::default(),
            space,
            hair,
            recording: None,
            done: None,
            versions: 0,
            hatches: HashMap::new(),
            patterns: HashMap::new(),
            palette: Vec::new(),
            palette_slot: None,
        }
    }

    /// A `COLORREF`: red, green and blue in its low bytes, or with 1 in its
    /// high byte the place of a colour in the selected palette.
    pub fn colorref(&self, v: u32) -> Rgb {
        if v >> 24 == 1 {
            return self
                .palette
                .get((v & 0xFFFF) as usize)
                .copied()
                .unwrap_or(BLACK);
        }
        [v as u8, (v >> 8) as u8, (v >> 16) as u8]
    }

    /// The palette at `slot` takes the place of what is selected.
    pub fn select_palette(&mut self, slot: usize) {
        if let Some(Object::Palette(colors)) = self.object(slot) {
            self.palette = colors;
            self.palette_slot = Some(slot);
        }
    }

    /// Some of a palette's colours changed, from `start`: the one at `slot`,
    /// or the one selected.
    pub fn set_palette_entries(&mut self, slot: Option<usize>, start: usize, colors: &[Rgb]) {
        let slot = slot.or(self.palette_slot);
        let change = |list: &mut Vec<Rgb>| {
            for (i, c) in colors.iter().enumerate() {
                if let Some(at) = list.get_mut(start + i) {
                    *at = *c;
                }
            }
        };
        if let Some(s) = slot
            && let Some(Some(Object::Palette(list))) = self.objects.get_mut(s)
        {
            change(list);
        }
        if slot == self.palette_slot {
            change(&mut self.palette);
        }
    }

    // --- Where a point lands -------------------------------------------

    /// Page space to the output's: the mapping mode, window and viewport.
    pub fn page(&self) -> Xform {
        let dc = &self.dc;
        let ratio = |v: f64, w: f64| {
            if w == 0.0 || !w.is_finite() {
                1.0
            } else {
                v / w
            }
        };
        let (sx, sy, vorg) = match self.space {
            Space::Frame { frame } => (
                ratio(frame.0, dc.win_ext.0),
                ratio(frame.1, dc.win_ext.1),
                (0.0, 0.0),
            ),
            Space::Device { ppmm } => {
                let fixed = |mm: f64| (ppmm.0 * mm, -ppmm.1 * mm);
                let (sx, sy) = match dc.map_mode {
                    2 => fixed(0.1),
                    3 => fixed(0.01),
                    4 => fixed(0.254),
                    5 => fixed(0.0254),
                    6 => fixed(25.4 / 1440.0),
                    7 | 8 => {
                        let sx = ratio(dc.vp_ext.0, dc.win_ext.0);
                        let sy = ratio(dc.vp_ext.1, dc.win_ext.1);
                        if dc.map_mode == 7 {
                            let s = sx.abs().min(sy.abs());
                            (s.copysign(sx), s.copysign(sy))
                        } else {
                            (sx, sy)
                        }
                    }
                    _ => (1.0, 1.0),
                };
                (sx, sy, dc.vp_org)
            }
        };
        Xform {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: vorg.0 - dc.win_org.0 * sx,
            f: vorg.1 - dc.win_org.1 * sy,
        }
    }

    /// Logical to the output's: the world transform, then the page's.
    pub fn m(&self) -> Xform {
        self.dc.world.then(&self.page())
    }

    fn dev(&mut self, x: f64, y: f64) -> (f64, f64) {
        let p = self.m().apply(x, y);
        if self.recording.is_none() {
            self.svg.reach.add(p.0, p.1);
        }
        p
    }

    fn devs(&mut self, pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let m = self.m();
        let out: Vec<_> = pts.iter().map(|&(x, y)| m.apply(x, y)).collect();
        if self.recording.is_none() {
            for p in &out {
                self.svg.reach.add(p.0, p.1);
            }
        }
        out
    }

    // --- State ---------------------------------------------------------

    pub fn save(&mut self) {
        if self.saved.len() < MOST_SAVED {
            self.saved.push(self.dc.clone());
        }
    }

    /// `n` below zero counts back from the last save; above it, names one.
    pub fn restore(&mut self, n: i32) {
        let depth = if n < 0 {
            self.saved.len().checked_sub(n.unsigned_abs() as usize)
        } else {
            (n as usize).checked_sub(1)
        };
        if let Some(depth) = depth.filter(|&d| d < self.saved.len()) {
            self.saved.truncate(depth + 1);
            if let Some(dc) = self.saved.pop() {
                self.dc = dc;
            }
        }
    }

    pub fn select(&mut self, object: Object) {
        match object {
            Object::Pen(p) => self.dc.pen = p,
            Object::Brush(b) => self.dc.brush = b,
            Object::Font(f) => self.dc.font = f,
            Object::Region(r) => {
                let d = self.region_path(&r, true);
                self.set_clip(vec![ClipPart { d, evenodd: false }]);
            }
            Object::Palette(colors) => self.palette = colors,
            Object::Other => {}
        }
    }

    /// The stock objects, by `GetStockObject`'s number.
    pub fn stock(n: u32) -> Option<Object> {
        let gray = |v: u8| Object::Brush(Brush::Solid([v, v, v]));
        Some(match n {
            0 => gray(255),
            1 => gray(192),
            2 => gray(128),
            3 => gray(64),
            4 => gray(0),
            5 => Object::Brush(Brush::Null),
            6 => Object::Pen(Pen::solid(WHITE)),
            7 => Object::Pen(Pen::solid(BLACK)),
            8 => Object::Pen(Pen::null()),
            15 => Object::Other,
            10..=17 => Object::Font(Font {
                family: if matches!(n, 10 | 11 | 16) { 0x30 } else { 0 },
                ..Font::default()
            }),
            18 => gray(255),
            19 => Object::Pen(Pen::solid(BLACK)),
            _ => return None,
        })
    }

    pub fn put_object(&mut self, slot: usize, object: Object) {
        if slot >= self.objects.len() {
            if slot > 1 << 16 {
                return;
            }
            self.objects.resize(slot + 1, None);
        }
        self.objects[slot] = Some(object);
    }

    /// A WMF's object takes the lowest free place in its table.
    pub fn add_object(&mut self, object: Object) {
        let slot = self
            .objects
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.objects.len());
        self.put_object(slot, object);
    }

    pub fn object(&self, slot: usize) -> Option<Object> {
        self.objects.get(slot).cloned().flatten()
    }

    pub fn delete_object(&mut self, slot: usize) {
        if let Some(o) = self.objects.get_mut(slot) {
            *o = None;
        }
    }

    // --- Clips ---------------------------------------------------------

    fn set_clip(&mut self, clip: Vec<ClipPart>) {
        self.versions += 1;
        self.dc.clip = clip;
        self.dc.clip_version = self.versions;
    }

    pub fn reset_clip(&mut self) {
        self.set_clip(Vec::new());
    }

    fn rect_path(&self, l: f64, t: f64, r: f64, b: f64) -> String {
        let m = self.m();
        let mut p = PathData::default();
        p.move_to(m.apply(l, t));
        p.line_to(m.apply(r, t));
        p.line_to(m.apply(r, b));
        p.line_to(m.apply(l, b));
        p.close();
        p.d
    }

    pub fn intersect_clip(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let d = self.rect_path(l, t, r, b);
        let mut clip = self.dc.clip.clone();
        clip.push(ClipPart { d, evenodd: false });
        self.set_clip(clip);
    }

    pub fn exclude_clip(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let d = format!("{}{}", far(), self.rect_path(l, t, r, b));
        let mut clip = self.dc.clip.clone();
        clip.push(ClipPart { d, evenodd: true });
        self.set_clip(clip);
    }

    /// A region's rectangles as a path: logical ones turned as a point is,
    /// a device's as they are.
    fn region_path(&self, rects: &[[f64; 4]], logical: bool) -> String {
        if logical {
            return rects
                .iter()
                .map(|r| self.rect_path(r[0], r[1], r[2], r[3]))
                .collect();
        }
        let mut d = String::new();
        for r in rects {
            let _ = write!(
                d,
                "M{} {}H{}V{}H{}Z",
                num(r[0]),
                num(r[1]),
                num(r[2]),
                num(r[3]),
                num(r[0])
            );
        }
        d
    }

    /// `RGN_AND`, `OR`, `XOR`, `DIFF`, `COPY`, by number, with a region's
    /// path or a path's.
    fn combine_clip(&mut self, d: Option<String>, evenodd: bool, mode: u32) {
        let mut clip = self.dc.clip.clone();
        match (mode, d) {
            (5, None) => clip.clear(),
            (5, Some(d)) => clip = vec![ClipPart { d, evenodd }],
            (1, Some(d)) => clip.push(ClipPart { d, evenodd }),
            (4, Some(d)) => clip.push(ClipPart {
                d: format!("{}{d}", far()),
                evenodd: true,
            }),
            // A union, or an either-but-not-both, of what was one shape.
            (2 | 3, Some(d)) => match clip.as_slice() {
                [] => {}
                [only] => {
                    clip = vec![ClipPart {
                        d: format!("{}{d}", only.d),
                        evenodd: mode == 3 || (only.evenodd && evenodd),
                    }]
                }
                _ => clip = vec![ClipPart { d, evenodd }],
            },
            _ => return,
        }
        self.set_clip(clip);
    }

    /// A device's rectangles, as an EMF's region record holds them.
    pub fn clip_region(&mut self, rects: Option<&[[f64; 4]]>, mode: u32) {
        let d = rects.map(|r| self.region_path(r, false));
        self.combine_clip(d, false, mode);
    }

    pub fn clip_path(&mut self, mode: u32) {
        if let Some(path) = self.done.take() {
            let evenodd = self.dc.evenodd;
            self.combine_clip(Some(path.d), evenodd, mode);
        }
    }

    // --- Paths ---------------------------------------------------------

    pub fn begin_path(&mut self) {
        self.recording = Some(PathData::default());
        self.done = None;
    }

    pub fn end_path(&mut self) {
        self.done = self.recording.take();
    }

    pub fn abort_path(&mut self) {
        self.recording = None;
        self.done = None;
    }

    pub fn close_figure(&mut self) {
        if let Some(p) = self.recording.as_mut() {
            p.close();
        }
    }

    pub fn fill_path(&mut self, fill: bool, stroke: bool) {
        if let Some(path) = self.done.take() {
            self.paint(&path, fill, stroke);
        }
    }

    // --- Drawing -------------------------------------------------------

    /// A figure: into the path being recorded, or drawn — filled when it is
    /// closed, as GDI fills a polygon and never a line.
    fn shape(&mut self, path: PathData, closed: bool) {
        if let Some(rec) = self.recording.as_mut() {
            rec.append(&path);
            return;
        }
        self.paint(&path, closed, true);
    }

    fn paint(&mut self, path: &PathData, fill: bool, stroke: bool) {
        if path.is_empty() {
            return;
        }
        let fill = if fill { self.fill_attr() } else { None };
        let stroke = if stroke { self.stroke_attr() } else { None };
        if fill.is_none() && stroke.is_none() {
            return;
        }
        let element = format!(
            r#"<path d="{}" {} {}/>"#,
            path.d,
            fill.unwrap_or_else(|| r#"fill="none""#.into()),
            stroke.unwrap_or_default()
        );
        self.put(&element);
    }

    fn put(&mut self, element: &str) {
        self.svg.clip(self.dc.clip_version, &self.dc.clip);
        self.svg.element(element);
    }

    fn fill_attr(&mut self) -> Option<String> {
        let paint = self.brush_paint(&self.dc.brush.clone())?;
        Some(format!(
            r#"fill="{paint}" fill-rule="{}""#,
            rule(self.dc.evenodd)
        ))
    }

    fn brush_paint(&mut self, brush: &Brush) -> Option<String> {
        Some(match brush {
            Brush::Null => return None,
            Brush::Solid(c) => color(*c),
            Brush::Hatch(style, c) => format!("url(#h{})", self.hatch(*style, *c)),
            Brush::Pattern(p) => format!("url(#p{})", self.pattern(p)),
        })
    }

    fn stroke_attr(&self) -> Option<String> {
        let pen = &self.dc.pen;
        if pen.is_null() {
            return None;
        }
        let m = self.m();
        let width = (pen.width * m.mean_scale()).max(self.hair);
        let cap = match pen.style & 0xF00 {
            0x100 => "square",
            0x200 => "butt",
            _ => "round",
        };
        let join = match pen.style & 0xF000 {
            0x1000 => "bevel",
            0x2000 => "miter",
            _ => "round",
        };
        // A geometric pen's dashes are as long as it is wide; a thin pen's
        // are a device's pixels.
        let unit = width.max(self.hair);
        let dashes: Vec<f64> = match pen.style & 0xF {
            1 => vec![18.0, 6.0],
            2 => vec![3.0, 3.0],
            3 => vec![9.0, 6.0, 3.0, 6.0],
            4 => vec![9.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            7 => pen
                .dashes
                .iter()
                .map(|d| d * m.mean_scale() / unit)
                .collect(),
            8 => vec![1.0, 1.0],
            _ => Vec::new(),
        };
        let mut out = format!(
            r#"stroke="{}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="{join}""#,
            color(pen.color),
            num(width)
        );
        if join == "miter" && self.dc.miter > 0.0 {
            let _ = write!(
                out,
                r#" stroke-miterlimit="{}""#,
                num(self.dc.miter.max(1.0))
            );
        }
        if dashes.iter().any(|d| *d > 0.0) {
            let list: Vec<String> = dashes.iter().map(|d| num(d * unit)).collect();
            let _ = write!(out, r#" stroke-dasharray="{}""#, list.join(" "));
        }
        Some(out)
    }

    /// A hatch brush as a tile eight pixels across: its lines in its
    /// colour, over the background colour when the mode is opaque.
    fn hatch(&mut self, style: u32, c: Rgb) -> u32 {
        let under = self.dc.bk_opaque.then_some(self.dc.bk_color);
        if let Some(&id) = self.hatches.get(&(style, c, under)) {
            return id;
        }
        let id = self.svg.id();
        let s = 8.0 * self.hair;
        let (h, s) = (num(s / 2.0), num(s));
        let lines = match style {
            0 => format!("M0 {h}H{s}"),
            1 => format!("M{h} 0V{s}"),
            2 => format!("M0 0L{s} {s}"),
            3 => format!("M0 {s}L{s} 0"),
            4 => format!("M0 {h}H{s}M{h} 0V{s}"),
            _ => format!("M0 0L{s} {s}M0 {s}L{s} 0"),
        };
        let mut def = format!(
            r#"<pattern id="h{id}" patternUnits="userSpaceOnUse" width="{s}" height="{s}">"#
        );
        if let Some(under) = under {
            let _ = write!(
                def,
                r#"<rect width="{s}" height="{s}" fill="{}"/>"#,
                color(under)
            );
        }
        let _ = write!(
            def,
            r#"<path d="{lines}" stroke="{}" stroke-width="{}" fill="none"/></pattern>"#,
            color(c),
            num(self.hair)
        );
        self.svg.define(&def);
        self.hatches.insert((style, c, under), id);
        id
    }

    /// A pattern brush's bitmap as a tile, a pixel of it a pixel of the
    /// device.
    fn pattern(&mut self, picture: &Rc<Picture>) -> u32 {
        let key = Rc::as_ptr(picture);
        if let Some(&id) = self.patterns.get(&key) {
            return id;
        }
        let id = self.svg.id();
        let (w, h) = (
            f64::from(picture.width) * self.hair,
            f64::from(picture.height) * self.hair,
        );
        let def = format!(
            r#"<pattern id="p{id}" patternUnits="userSpaceOnUse" width="{w}" height="{h}"><image width="{w}" height="{h}" preserveAspectRatio="none" xlink:href="{}"/></pattern>"#,
            picture.href,
            w = num(w),
            h = num(h)
        );
        self.svg.define(&def);
        self.patterns.insert(key, id);
        id
    }

    pub fn move_to(&mut self, x: f64, y: f64) {
        self.dc.cur = (x, y);
        if self.recording.is_some() {
            let p = self.m().apply(x, y);
            if let Some(rec) = self.recording.as_mut() {
                rec.move_to(p);
            }
        }
    }

    /// A figure on from the current position: a recorded one continues the
    /// open figure, or starts one there.
    fn begun_here(&mut self) -> PathData {
        let mut p = PathData::default();
        let cur = self.dc.cur;
        let start = self.dev(cur.0, cur.1);
        match self.recording.as_ref().and_then(|r| r.last) {
            Some(last) if same(last, start) => {}
            _ => p.move_to(start),
        }
        // A recorded figure goes on from where the path is.
        if p.is_empty() {
            p.last = Some(start);
        }
        p
    }

    pub fn line_to(&mut self, x: f64, y: f64) {
        self.polyline_to(&[(x, y)]);
    }

    pub fn polyline_to(&mut self, pts: &[(f64, f64)]) {
        let Some(&last) = pts.last() else { return };
        let mut p = self.begun_here();
        for q in self.devs(pts) {
            p.line_to(q);
        }
        self.dc.cur = last;
        self.shape(p, false);
    }

    pub fn polyline(&mut self, pts: &[(f64, f64)]) {
        if pts.len() < 2 {
            return;
        }
        let mut p = PathData::default();
        for (i, q) in self.devs(pts).into_iter().enumerate() {
            if i == 0 { p.move_to(q) } else { p.line_to(q) }
        }
        self.shape(p, false);
    }

    pub fn polygon(&mut self, pts: &[(f64, f64)]) {
        self.poly_polygon(&[pts.to_vec()]);
    }

    pub fn poly_polygon(&mut self, polys: &[Vec<(f64, f64)>]) {
        let mut p = PathData::default();
        for poly in polys.iter().filter(|p| p.len() >= 2) {
            for (i, q) in self.devs(poly).into_iter().enumerate() {
                if i == 0 { p.move_to(q) } else { p.line_to(q) }
            }
            p.close();
        }
        self.shape(p, true);
    }

    pub fn poly_polyline(&mut self, polys: &[Vec<(f64, f64)>]) {
        let mut p = PathData::default();
        for poly in polys.iter().filter(|p| p.len() >= 2) {
            for (i, q) in self.devs(poly).into_iter().enumerate() {
                if i == 0 { p.move_to(q) } else { p.line_to(q) }
            }
        }
        self.shape(p, false);
    }

    /// Béziers, three points each: from the first point, or from the
    /// current position (`PolyBezierTo`).
    pub fn bezier(&mut self, pts: &[(f64, f64)], to: bool) {
        let (mut p, rest) = if to {
            (self.begun_here(), pts)
        } else {
            let Some((&first, rest)) = pts.split_first() else {
                return;
            };
            let mut p = PathData::default();
            let q = self.dev(first.0, first.1);
            p.move_to(q);
            (p, rest)
        };
        let d = self.devs(rest);
        for c in d.as_chunks::<3>().0 {
            p.cubic_to(c[0], c[1], c[2]);
        }
        if to && let Some(&last) = rest.as_chunks::<3>().0.last().map(|c| &c[2]) {
            self.dc.cur = last;
        }
        self.shape(p, false);
    }

    /// `PolyDraw`: each point with what it is — a move, a line, a Bézier's
    /// point — and whether it closes its figure.
    pub fn poly_draw(&mut self, pts: &[(f64, f64)], kinds: &[u8]) {
        let mut p = self.begun_here();
        let d = self.devs(pts);
        let mut i = 0;
        while i < d.len().min(kinds.len()) {
            let kind = kinds[i];
            match kind & !1 {
                6 => p.move_to(d[i]),
                2 => p.line_to(d[i]),
                4 if i + 2 < d.len() => {
                    p.cubic_to(d[i], d[i + 1], d[i + 2]);
                    i += 2;
                }
                _ => {}
            }
            if kinds.get(i).is_some_and(|k| k & 1 != 0) {
                p.close();
            }
            self.dc.cur = pts[i];
            i += 1;
        }
        self.shape(p, false);
    }

    pub fn rectangle(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let pts = self.devs(&[(l, t), (r, t), (r, b), (l, b)]);
        let mut p = PathData::default();
        p.move_to(pts[0]);
        for q in &pts[1..] {
            p.line_to(*q);
        }
        p.close();
        self.shape(p, true);
    }

    pub fn round_rect(&mut self, l: f64, t: f64, r: f64, b: f64, w: f64, h: f64) {
        let (l, r) = (l.min(r), l.max(r));
        let (t, b) = (t.min(b), t.max(b));
        let rx = (w.abs() / 2.0).min((r - l) / 2.0);
        let ry = (h.abs() / 2.0).min((b - t) / 2.0);
        if rx <= 0.0 || ry <= 0.0 {
            self.rectangle(l, t, r, b);
            return;
        }
        let mut pts: Vec<(f64, f64)> = Vec::new();
        let mut p = PathData::default();
        let m = self.m();
        let corner = |cx: f64, cy: f64, from: f64, p: &mut PathData, pts: &mut Vec<(f64, f64)>| {
            ellipse_part(&m, (cx, cy), (rx, ry), from, FRAC_PI_2, p, pts);
        };
        // Clockwise on a page whose y goes down: top right, bottom right,
        // bottom left, top left.
        p.move_to(m.apply(l + rx, t));
        p.line_to(m.apply(r - rx, t));
        corner(r - rx, t + ry, -FRAC_PI_2, &mut p, &mut pts);
        p.line_to(m.apply(r, b - ry));
        corner(r - rx, b - ry, 0.0, &mut p, &mut pts);
        p.line_to(m.apply(l + rx, b));
        corner(l + rx, b - ry, FRAC_PI_2, &mut p, &mut pts);
        p.line_to(m.apply(l, t + ry));
        corner(l + rx, t + ry, PI, &mut p, &mut pts);
        p.close();
        self.devs(&[(l, t), (r, b)]);
        self.shape(p, true);
    }

    pub fn ellipse(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let c = ((l + r) / 2.0, (t + b) / 2.0);
        let rad = ((r - l).abs() / 2.0, (b - t).abs() / 2.0);
        let m = self.m();
        let mut p = PathData::default();
        let mut pts = Vec::new();
        p.move_to(m.apply(c.0 + rad.0, c.1));
        ellipse_part(&m, c, rad, 0.0, TAU, &mut p, &mut pts);
        p.close();
        self.devs(&[(l, t), (r, b)]);
        self.shape(p, true);
    }

    /// An arc of the ellipse in a box, from where the line through its
    /// centre and `start` meets it to where `end`'s does, in the arc
    /// direction: drawn as it is, from the current position, closed by a
    /// chord, or by two radii.
    pub fn arc(&mut self, kind: Arc, b: [f64; 4], start: (f64, f64), end: (f64, f64)) {
        let c = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let rad = ((b[2] - b[0]).abs() / 2.0, (b[3] - b[1]).abs() / 2.0);
        if rad.0 <= 0.0 || rad.1 <= 0.0 {
            return;
        }
        let at = |p: (f64, f64)| ((p.1 - c.1) / rad.1).atan2((p.0 - c.0) / rad.0);
        let (t0, t1) = (at(start), at(end));
        let m = self.m();
        // In compatible mode the direction is the device's, which a page
        // whose y goes up turns over; in advanced mode it is the page's own.
        let clockwise = if self.dc.advanced {
            self.dc.arc_clockwise
        } else {
            self.dc.arc_clockwise ^ (self.page().det() < 0.0)
        };
        let mut sweep = t1 - t0;
        if clockwise {
            while sweep <= 0.0 {
                sweep += TAU;
            }
        } else {
            while sweep >= 0.0 {
                sweep -= TAU;
            }
        }
        let first = (c.0 + rad.0 * t0.cos(), c.1 + rad.1 * t0.sin());
        let last = (c.0 + rad.0 * t1.cos(), c.1 + rad.1 * t1.sin());
        let mut p = if kind == Arc::OpenTo {
            let mut p = self.begun_here();
            p.line_to(m.apply(first.0, first.1));
            p
        } else {
            let mut p = PathData::default();
            if kind == Arc::Pie {
                p.move_to(m.apply(c.0, c.1));
                p.line_to(m.apply(first.0, first.1));
            } else {
                p.move_to(m.apply(first.0, first.1));
            }
            p
        };
        let mut pts = Vec::new();
        ellipse_part(&m, c, rad, t0, sweep, &mut p, &mut pts);
        self.devs(&pts);
        if kind == Arc::OpenTo {
            self.dc.cur = last;
        }
        let closed = matches!(kind, Arc::Chord | Arc::Pie);
        if closed {
            p.close();
        }
        self.shape(p, closed);
    }

    /// `AngleArc`: a line from the current position, then an arc of a circle
    /// from an angle through a sweep, both in degrees counter-clockwise.
    pub fn angle_arc(&mut self, c: (f64, f64), r: f64, start: f64, sweep: f64) {
        let m = self.m();
        // Counter-clockwise on the page as it is seen: a page whose y goes
        // up has its angles the mathematician's way round.
        let up = if self.page().det() < 0.0 { 1.0 } else { -1.0 };
        let (t0, sw) = (start.to_radians(), sweep.to_radians());
        let first = (c.0 + r * t0.cos(), c.1 + up * r * t0.sin());
        let mut p = self.begun_here();
        p.line_to(m.apply(first.0, first.1));
        let mut pts = Vec::new();
        ellipse_part(&m, c, (r, up * r), t0, sw, &mut p, &mut pts);
        self.devs(&pts);
        let t1 = t0 + sw;
        self.dc.cur = (c.0 + r * t1.cos(), c.1 + up * r * t1.sin());
        self.shape(p, false);
    }

    pub fn set_pixel(&mut self, x: f64, y: f64, c: Rgb) {
        let p = self.dev(x, y);
        let element = format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"/>"#,
            num(p.0),
            num(p.1),
            num(self.hair),
            num(self.hair),
            color(c)
        );
        self.put(&element);
    }

    /// A rectangle filled by the brush and the raster operation of a
    /// `PatBlt`, or of a `BitBlt` with no source.
    pub fn pat_blt(&mut self, x: f64, y: f64, w: f64, h: f64, rop: u32) {
        let fill = match (rop >> 16) & 0xff {
            0x00 => Brush::Solid(BLACK),
            0xff => Brush::Solid(WHITE),
            0xf0 | 0x5a => self.dc.brush.clone(),
            _ => return,
        };
        let pts = self.devs(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
        let mut p = PathData::default();
        p.move_to(pts[0]);
        for q in &pts[1..] {
            p.line_to(*q);
        }
        p.close();
        if let Some(paint) = self.brush_paint(&fill) {
            self.put(&format!(r#"<path d="{}" fill="{paint}"/>"#, p.d));
        }
    }

    /// A region's rectangles filled with a brush, or framed in its colour.
    pub fn fill_region(&mut self, rects: &[[f64; 4]], logical: bool, brush: &Brush, frame: bool) {
        if rects.is_empty() {
            return;
        }
        for r in rects {
            let (a, b) = if logical {
                (self.dev(r[0], r[1]), self.dev(r[2], r[3]))
            } else {
                ((r[0], r[1]), (r[2], r[3]))
            };
            self.svg.reach.add(a.0, a.1);
            self.svg.reach.add(b.0, b.1);
        }
        let d = self.region_path(rects, logical);
        let element = if frame {
            let c = match brush {
                Brush::Solid(c) | Brush::Hatch(_, c) => *c,
                _ => BLACK,
            };
            format!(
                r#"<path d="{d}" fill="none" stroke="{}" stroke-width="{}"/>"#,
                color(c),
                num(self.hair)
            )
        } else {
            let Some(paint) = self.brush_paint(brush) else {
                return;
            };
            format!(r#"<path d="{d}" fill="{paint}"/>"#)
        };
        self.put(&element);
    }

    /// A gradient across a rectangle, one colour at its start and another
    /// at its end, along x or along y.
    pub fn gradient_rect(&mut self, a: (f64, f64), b: (f64, f64), from: Rgb, to: Rgb, down: bool) {
        let id = self.svg.id();
        let m = self.m();
        let p0 = m.apply(a.0, a.1);
        let p1 = if down {
            m.apply(a.0, b.1)
        } else {
            m.apply(b.0, a.1)
        };
        self.svg.define(&format!(
            r#"<linearGradient id="g{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>"#,
            num(p0.0),
            num(p0.1),
            num(p1.0),
            num(p1.1),
            color(from),
            color(to)
        ));
        let pts = self.devs(&[a, (b.0, a.1), b, (a.0, b.1)]);
        let mut p = PathData::default();
        p.move_to(pts[0]);
        for q in &pts[1..] {
            p.line_to(*q);
        }
        p.close();
        self.put(&format!(r#"<path d="{}" fill="url(#g{id})"/>"#, p.d));
    }

    /// A triangle shaded between its corners' colours, drawn in their mean.
    pub fn gradient_triangle(&mut self, pts: [(f64, f64); 3], colors: [Rgb; 3]) {
        let mean: Vec<u8> = (0..3)
            .map(|k| {
                ((u16::from(colors[0][k]) + u16::from(colors[1][k]) + u16::from(colors[2][k])) / 3)
                    as u8
            })
            .collect();
        let d = self.devs(&pts);
        let mut p = PathData::default();
        p.move_to(d[0]);
        p.line_to(d[1]);
        p.line_to(d[2]);
        p.close();
        self.put(&format!(
            r#"<path d="{}" fill="{}"/>"#,
            p.d,
            color([mean[0], mean[1], mean[2]])
        ));
    }

    /// A bitmap stretched over a logical rectangle, its raster operation
    /// as near as SVG's blending comes.
    pub fn image(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        picture: &Picture,
        rop: u32,
        opacity: f64,
    ) {
        if self.recording.is_some() || w == 0.0 || h == 0.0 {
            return;
        }
        let blend = match (rop >> 16) & 0xff {
            0x88 => Some("multiply"),
            0xee => Some("screen"),
            0x66 => Some("difference"),
            0xaa => return,
            _ => None,
        };
        let (pw, ph) = (f64::from(picture.width), f64::from(picture.height));
        let to = Xform {
            a: w / pw,
            b: 0.0,
            c: 0.0,
            d: h / ph,
            e: x,
            f: y,
        }
        .then(&self.m());
        if !to.is_finite() {
            return;
        }
        for (cx, cy) in [(0.0, 0.0), (pw, 0.0), (pw, ph), (0.0, ph)] {
            let p = to.apply(cx, cy);
            self.svg.reach.add(p.0, p.1);
        }
        let mut element = format!(
            r#"<image width="{}" height="{}" preserveAspectRatio="none" transform="{}""#,
            picture.width,
            picture.height,
            matrix(&to)
        );
        if opacity < 1.0 {
            let _ = write!(element, r#" opacity="{}""#, num(opacity));
        }
        if let Some(blend) = blend {
            let _ = write!(element, r#" style="mix-blend-mode:{blend}""#);
        }
        let _ = write!(element, r#" xlink:href="{}"/>"#, picture.href);
        self.put(&element);
    }

    /// `ExtTextOut`: `text` at a logical point, its characters `dx` apart
    /// where the record says, an opaque rectangle under it and a clip
    /// around it where its options say.
    pub fn text(
        &mut self,
        x: f64,
        y: f64,
        text: &str,
        dx: Option<&[f64]>,
        options: u32,
        rect: Option<[f64; 4]>,
    ) {
        let m = self.m();
        if options & 0x2 != 0
            && let Some(r) = rect
        {
            let pts = self.devs(&[(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]);
            let mut p = PathData::default();
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            p.close();
            let element = format!(r#"<path d="{}" fill="{}"/>"#, p.d, color(self.dc.bk_color));
            self.put(&element);
        }
        // Glyph numbers name nothing without the font they number, and a
        // path's text is its outlines, which are not known here.
        if text.is_empty() || options & 0x10 != 0 || self.recording.is_some() {
            return;
        }
        let dc = self.dc.clone();
        let font = &dc.font;
        let (rx, ry) = if dc.text_align & 1 != 0 {
            dc.cur
        } else {
            (x, y)
        };
        let at = self.dev(rx, ry);
        let em_logical = if font.height < 0.0 {
            -font.height
        } else {
            font.height / 1.12
        };
        let em = if em_logical > 0.0 {
            em_logical * m.scale_y()
        } else {
            12.0 * self.hair
        };
        if !(em.is_finite() && em > 0.0) {
            return;
        }
        let turn = -font.escapement / 10.0
            + if dc.advanced {
                dc.world.b.atan2(dc.world.a).to_degrees()
            } else {
                0.0
            };
        // Each character with where it starts along the line, when the
        // record says; UTF-16's two halves of one character have a step each.
        let step = if options & 0x2000 != 0 { 2 } else { 1 };
        let symbol = is_symbol(font);
        let mut chars: Vec<(char, f64)> = Vec::new();
        let mut along = 0.0;
        let mut units = 0usize;
        for c in text.chars() {
            let start = along;
            if let Some(dx) = dx {
                for k in 0..c.len_utf16() {
                    along += dx.get((units + k) * step).copied().unwrap_or(0.0) * m.scale_x();
                }
            }
            units += c.len_utf16();
            if (c as u32) >= 0x20 && c != '\u{fffe}' && c != '\u{ffff}' {
                chars.push((if symbol { from_symbol(c) } else { c }, start));
            }
        }
        if chars.is_empty() {
            return;
        }
        let total = along;
        // A script whose letters join or reorder is shaped as a whole: put
        // one by one, Arabic falls apart, so only where it starts is kept.
        let shaped = chars.iter().any(|(c, _)| joins(*c));
        let placed = dx.is_some() && total.abs() > 0.0 && !shaped;
        let horizontal = dc.text_align & 6;
        let shift = match (placed, horizontal) {
            (true, 6) => -total / 2.0,
            (true, 2) => -total,
            _ => 0.0,
        };
        let baseline = match dc.text_align & 24 {
            24 => 0.0,
            8 => -0.22 * em,
            _ => 0.9 * em,
        };
        // Where the line reaches, roughly: its glyphs are not measured here.
        let long = if dx.is_some() && total.abs() > 0.0 {
            total
        } else {
            em * 0.55 * chars.len() as f64
        };
        let (cos, sin) = (turn.to_radians().cos(), turn.to_radians().sin());
        let start = match (placed, horizontal) {
            (true, _) => shift,
            (false, 2) => -long,
            (false, 6) => -long / 2.0,
            _ => 0.0,
        };
        for (along, down) in [(start, baseline - em), (start + long, baseline + 0.3 * em)] {
            self.svg.reach.add(
                at.0 + along * cos - down * sin,
                at.1 + along * sin + down * cos,
            );
        }
        let mut element = String::new();
        let clipped = options & 0x4 != 0 && rect.is_some();
        if clipped && let Some(r) = rect {
            let d = self.rect_path(r[0], r[1], r[2], r[3]);
            let id = self.svg.id();
            self.svg.define(&format!(
                r#"<clipPath id="c{id}" clipPathUnits="userSpaceOnUse"><path d="{d}"/></clipPath>"#
            ));
            let _ = write!(element, r#"<g clip-path="url(#c{id})">"#);
        }
        let _ = write!(
            element,
            r#"<text transform="translate({} {}){}" font-family="{}" font-size="{}""#,
            num(at.0),
            num(at.1),
            if turn.abs() > 1e-6 {
                format!(" rotate({})", num(turn))
            } else {
                String::new()
            },
            if symbol {
                "'DejaVu Serif', 'DejaVu Sans', serif".to_string()
            } else {
                families(font, chars.iter().any(|(c, _)| ideograph(*c)))
            },
            num(em)
        );
        if font.weight >= 550 {
            let _ = write!(
                element,
                r#" font-weight="{}""#,
                font.weight.min(900) / 100 * 100
            );
        }
        if font.italic {
            element.push_str(r#" font-style="italic""#);
        }
        match (font.underline, font.strike) {
            (true, true) => element.push_str(r#" text-decoration="underline line-through""#),
            (true, false) => element.push_str(r#" text-decoration="underline""#),
            (false, true) => element.push_str(r#" text-decoration="line-through""#),
            _ => {}
        }
        if !placed {
            match horizontal {
                6 => element.push_str(r#" text-anchor="middle""#),
                2 => element.push_str(r#" text-anchor="end""#),
                _ => {}
            }
        }
        let _ = write!(
            element,
            r#" fill="{}" xml:space="preserve" y="{}""#,
            color(dc.text_color),
            num(baseline)
        );
        if placed {
            let xs: Vec<String> = chars.iter().map(|(_, x)| num(shift + x)).collect();
            let _ = write!(element, r#" x="{}""#, xs.join(" "));
        } else if shaped && dx.is_some() && total.abs() > 0.0 {
            // Shaped as a whole, then made as long as the writer measured it.
            let _ = write!(
                element,
                r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#,
                num(total.abs())
            );
        }
        element.push('>');
        let words: String = chars.iter().map(|(c, _)| *c).collect();
        element.push_str(&escape(&words));
        element.push_str("</text>");
        if clipped {
            element.push_str("</g>");
        }
        self.put(&element);
        if dc.text_align & 1 != 0 {
            let width = if dx.is_some() && total.abs() > 0.0 {
                total / m.scale_x().max(1e-9)
            } else {
                em_logical * 0.5 * chars.len() as f64
            };
            let turn = (font.escapement / 10.0).to_radians();
            self.dc.cur = (rx + width * turn.cos(), ry - width * turn.sin());
        }
    }
}

/// Part of an ellipse as Béziers of a quarter turn at most, from `t0`
/// through `sweep` radians, turned by `m`; the points it passes through
/// are added to `pts`.
fn ellipse_part(
    m: &Xform,
    c: (f64, f64),
    r: (f64, f64),
    t0: f64,
    sweep: f64,
    p: &mut PathData,
    pts: &mut Vec<(f64, f64)>,
) {
    if !sweep.is_finite() || sweep == 0.0 {
        return;
    }
    let n = (sweep.abs() / FRAC_PI_2).ceil().clamp(1.0, 64.0) as usize;
    let step = sweep / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |t: f64| (c.0 + r.0 * t.cos(), c.1 + r.1 * t.sin());
    let tangent = |t: f64| (-r.0 * t.sin(), r.1 * t.cos());
    for i in 0..n {
        let a = t0 + step * i as f64;
        let b = a + step;
        let (pa, pb) = (at(a), at(b));
        let (ta, tb) = (tangent(a), tangent(b));
        let c1 = (pa.0 + k * ta.0, pa.1 + k * ta.1);
        let c2 = (pb.0 - k * tb.0, pb.1 - k * tb.1);
        p.cubic_to(
            m.apply(c1.0, c1.1),
            m.apply(c2.0, c2.1),
            m.apply(pb.0, pb.1),
        );
        pts.push(pa);
        pts.push(pb);
    }
}

fn same(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
}

/// Everywhere: what a clip is cut out of.
fn far() -> String {
    format!("M{a} {a}H{b}V{b}H{a}Z", a = -FAR, b = FAR)
}

/// A font's face first, then faces a free system has that are drawn alike,
/// then its kind. For Chinese, Japanese or Korean, the faces that have them
/// come before the alike ones, which do not.
fn families(font: &Font, ideographs: bool) -> String {
    let face: String = font
        .face
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '<' | '>' | '&' | ',' | '\0'))
        .collect();
    let face = face.trim();
    let lower = face.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let kind = if has(&[
        "courier",
        "mono",
        "consol",
        "lucida console",
        "fixedsys",
        "terminal",
    ]) || font.family & 0xF0 == 0x30
    {
        "monospace"
    } else if has(&[
        "times", "roman", "serif", "georgia", "garamond", "cambria", "bookman", "palatino",
    ]) && !has(&["sans"])
        || font.family & 0xF0 == 0x10
    {
        "serif"
    } else {
        "sans-serif"
    };
    let alike = match kind {
        "monospace" => "'Liberation Mono', 'DejaVu Sans Mono'",
        "serif" => "'Liberation Serif', 'DejaVu Serif'",
        _ => "'Liberation Sans', 'DejaVu Sans'",
    };
    let alike = if ideographs {
        format!(
            "'Noto Sans CJK JP', 'Noto Sans CJK SC', 'Source Han Sans', 'Droid Sans Fallback', \
             'WenQuanYi Micro Hei', {alike}"
        )
    } else {
        alike.to_string()
    };
    if face.is_empty() {
        format!("{alike}, {kind}")
    } else {
        format!("'{face}', {alike}, {kind}")
    }
}

/// Windows' Symbol, and the faces made after it — MathType's Euclid Symbol —
/// whose characters are Adobe's symbol set at the places of Latin ones.
fn is_symbol(font: &Font) -> bool {
    let face = font.face.trim().to_ascii_lowercase();
    face == "symbol"
        || face == "euclid symbol"
        || face == "mt symbol"
        || font.charset == 2 && face.ends_with(" symbol")
}

/// A character of Symbol, by its place there or that place moved into the
/// private area, as the character it draws.
fn from_symbol(c: char) -> char {
    let code = c as u32;
    let at = match code {
        0xF020..=0xF0FF => code - 0xF020,
        0x20..=0xFF => code - 0x20,
        _ => return c,
    };
    match SYMBOL.get(at as usize) {
        Some(&0) | None => c,
        Some(&u) => char::from_u32(u32::from(u)).unwrap_or(c),
    }
}

/// Adobe's symbol set from 0x20, as Unicode; the pieces of large brackets,
/// braces and integrals are Unicode's own pieces, not the private ones.
#[rustfmt::skip]
const SYMBOL: [u16; 224] = [
    0x0020, 0x0021, 0x2200, 0x0023, 0x2203, 0x0025, 0x0026, 0x220B, 0x0028, 0x0029, 0x2217, 0x002B, 0x002C, 0x2212, 0x002E, 0x002F,
    0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, 0x0038, 0x0039, 0x003A, 0x003B, 0x003C, 0x003D, 0x003E, 0x003F,
    0x2245, 0x0391, 0x0392, 0x03A7, 0x0394, 0x0395, 0x03A6, 0x0393, 0x0397, 0x0399, 0x03D1, 0x039A, 0x039B, 0x039C, 0x039D, 0x039F,
    0x03A0, 0x0398, 0x03A1, 0x03A3, 0x03A4, 0x03A5, 0x03C2, 0x03A9, 0x039E, 0x03A8, 0x0396, 0x005B, 0x2234, 0x005D, 0x22A5, 0x005F,
    0x203E, 0x03B1, 0x03B2, 0x03C7, 0x03B4, 0x03B5, 0x03C6, 0x03B3, 0x03B7, 0x03B9, 0x03D5, 0x03BA, 0x03BB, 0x03BC, 0x03BD, 0x03BF,
    0x03C0, 0x03B8, 0x03C1, 0x03C3, 0x03C4, 0x03C5, 0x03D6, 0x03C9, 0x03BE, 0x03C8, 0x03B6, 0x007B, 0x007C, 0x007D, 0x223C, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0x20AC, 0x03D2, 0x2032, 0x2264, 0x2044, 0x221E, 0x0192, 0x2663, 0x2666, 0x2665, 0x2660, 0x2194, 0x2190, 0x2191, 0x2192, 0x2193,
    0x00B0, 0x00B1, 0x2033, 0x2265, 0x00D7, 0x221D, 0x2202, 0x2022, 0x00F7, 0x2260, 0x2261, 0x2248, 0x2026, 0x23D0, 0x23AF, 0x21B5,
    0x2135, 0x2111, 0x211C, 0x2118, 0x2297, 0x2295, 0x2205, 0x2229, 0x222A, 0x2283, 0x2287, 0x2284, 0x2282, 0x2286, 0x2208, 0x2209,
    0x2220, 0x2207, 0x00AE, 0x00A9, 0x2122, 0x220F, 0x221A, 0x22C5, 0x00AC, 0x2227, 0x2228, 0x21D4, 0x21D0, 0x21D1, 0x21D2, 0x21D3,
    0x25CA, 0x2329, 0x00AE, 0x00A9, 0x2122, 0x2211, 0x239B, 0x239C, 0x239D, 0x23A1, 0x23A2, 0x23A3, 0x23A7, 0x23A8, 0x23A9, 0x23AA,
    0, 0x232A, 0x222B, 0x2320, 0x23AE, 0x2321, 0x239E, 0x239F, 0x23A0, 0x23A4, 0x23A5, 0x23A6, 0x23AB, 0x23AC, 0x23AD, 0,
];

/// A letter of a script that is shaped — joined, reordered, marked — and
/// not set one letter after another.
fn joins(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0FFF | 0x1000..=0x109F
        | 0x1780..=0x18AF | 0x200C..=0x200F | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// A character of Chinese, Japanese or Korean, which a Latin face lacks.
fn ideograph(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Eight-bit text in the code page of a font's character set.
pub(crate) fn decode(bytes: &[u8], charset: u8) -> String {
    use encoding_rs::*;
    let encoding = match charset {
        // A symbol font's bytes are its own places, not a code page's.
        2 => return bytes.iter().map(|&b| char::from(b)).collect(),
        77 => MACINTOSH,
        128 => SHIFT_JIS,
        129 => EUC_KR,
        134 => GBK,
        136 => BIG5,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        163 => WINDOWS_1258,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => WINDOWS_1252,
    };
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}
