//! A drawing exchanged between CAD programs (`.dxf`), seen from above as SVG:
//! lines, arcs, curves, blocks, hatches, dimensions and text, in the colours
//! of their layers, on white. Not drawn: line types, a layout's sheets where
//! there is a model, a solid's own description (`3DSOLID`) and what a program
//! added of its own.

mod colour;
mod entity;
mod hatch;
mod ink;
mod pairs;
mod shapes;
mod words;

use std::collections::HashMap;

use crate::Drawing;
use crate::xform::Xform;
use colour::aci;
use entity::Entity;
use ink::Ink;
use pairs::Pairs;

/// Blocks within blocks, and entities drawn in all: a block drawn a
/// thousand times counts a thousand times.
const DEEPEST: usize = 16;
const MOST_ENTITIES: usize = 1_000_000;

/// The signature of the form kept in bytes; the usual one is text.
pub(crate) const BINARY: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

/// Whether a file's first bytes begin a drawing: a pair of lines, `0` and
/// `SECTION`, comments before it or not.
pub fn is_dxf(head: &[u8]) -> bool {
    if head.starts_with(BINARY) {
        return true;
    }
    let mut lines = head.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    loop {
        match (lines.next(), lines.next()) {
            (Some(b"999"), Some(_)) => {}
            (Some(b"0"), Some(b"SECTION")) => return true,
            _ => return false,
        }
    }
}

/// The drawing in `bytes`; None where nothing in it is drawn.
pub fn dxf(bytes: &[u8]) -> Option<Drawing> {
    let text = pairs::text(bytes);
    let mut plan = Plan::read(&text);
    let entities = plan.entities?;
    let top = Within {
        at: Xform::ID,
        colour: aci(7),
        deep: 0,
    };
    // The model; the sheets it is laid out on only where there is none.
    plan.draw(entities, &top, false);
    if plan.ink.is_empty() {
        plan.draw(entities, &top, true);
    }
    plan.ink.svg()
}

struct Layer {
    colour: [u8; 3],
    hidden: bool,
}

struct Block<'a> {
    base: (f64, f64),
    body: Pairs<'a>,
}

struct Plan<'a> {
    layers: HashMap<String, Layer>,
    blocks: HashMap<String, Block<'a>>,
    entities: Option<Pairs<'a>>,
    ink: Ink,
    drawn: usize,
}

/// Where a run of entities is drawn, and the colour of what is drawn it.
struct Within {
    at: Xform,
    colour: [u8; 3],
    deep: usize,
}

/// A line of many points as older files keep it: a `POLYLINE`, its `VERTEX`
/// entities, a `SEQEND`.
struct Open<'a> {
    line: Entity<'a>,
    points: Vec<Entity<'a>>,
}

impl<'a> Plan<'a> {
    fn read(text: &'a str) -> Plan<'a> {
        let mut plan = Plan {
            layers: HashMap::new(),
            blocks: HashMap::new(),
            entities: None,
            ink: Ink::default(),
            drawn: 0,
        };
        let mut pairs = Pairs::new(text);
        loop {
            let from = pairs;
            let Some(e) = Entity::next(&mut pairs) else {
                return plan;
            };
            match (e.kind, e.text(2)) {
                ("SECTION", Some("ENTITIES")) => plan.entities = Some(pairs),
                ("LAYER", Some(name)) => {
                    let colour = e.int(62).unwrap_or(7);
                    let layer = Layer {
                        colour: e.hue().over(aci(colour.abs()), aci(7)),
                        hidden: colour < 0 || e.int(70).unwrap_or(0) & 1 == 1,
                    };
                    plan.layers.insert(name.to_uppercase(), layer);
                }
                ("BLOCK", Some(name)) => {
                    let block = Block {
                        base: e.point(10).unwrap_or_default(),
                        body: pairs,
                    };
                    plan.blocks.insert(name.to_uppercase(), block);
                }
                _ => debug_assert!(pairs.at() > from.at()),
            }
        }
    }

    /// Every entity from `from` to the end of its section or its block.
    fn draw(&mut self, from: Pairs<'a>, within: &Within, sheets: bool) {
        let mut pairs = from;
        let mut open: Option<Open<'a>> = None;
        while let Some(e) = Entity::next(&mut pairs) {
            if matches!(e.kind, "ENDSEC" | "ENDBLK" | "EOF") {
                break;
            }
            self.drawn += 1;
            if self.drawn > MOST_ENTITIES || self.ink.full() {
                break;
            }
            match e.kind {
                "VERTEX" => {
                    if let Some(o) = &mut open {
                        o.points.push(e);
                    }
                    continue;
                }
                "SEQEND" => {
                    if let Some(o) = open.take() {
                        self.one(&o.line, &o.points, within, sheets);
                    }
                    continue;
                }
                "POLYLINE" => {
                    open = Some(Open {
                        line: e,
                        points: Vec::new(),
                    });
                    continue;
                }
                _ => {}
            }
            self.one(&e, &[], within, sheets);
        }
    }

    fn one(&mut self, e: &Entity<'a>, points: &[Entity<'a>], within: &Within, sheets: bool) {
        let on_sheet = e.int(67) == Some(1);
        if e.int(60) == Some(1) || (within.deep == 0 && on_sheet != sheets) {
            return;
        }
        let layer = self.layers.get(&e.text(8).unwrap_or("0").to_uppercase());
        if layer.is_some_and(|l| l.hidden) {
            return;
        }
        // On layer 0 a block's part takes what the block is drawn with.
        let of_layer = match (e.text(8), within.deep) {
            (Some("0") | None, 1..) => within.colour,
            _ => layer.map_or(aci(7), |l| l.colour),
        };
        let colour = e.hue().over(of_layer, within.colour);
        match e.kind {
            "INSERT" | "ACAD_TABLE" => self.insert(e, within, colour),
            // A dimension is kept drawn, in a block of its own.
            "DIMENSION" => self.block(e.text(2), within.at, colour, within.deep),
            _ => shapes::draw(e, points, &within.at, colour, &mut self.ink),
        }
    }

    /// A block where it is put: once, or in rows and columns.
    fn insert(&mut self, e: &Entity, within: &Within, colour: [u8; 3]) {
        let Some(base) = e
            .text(2)
            .and_then(|n| self.blocks.get(&n.to_uppercase()))
            .map(|b| b.base)
        else {
            return;
        };
        let (sx, sy) = (e.num(41).unwrap_or(1.0), e.num(42).unwrap_or(1.0));
        let (sin, cos) = e.num(50).unwrap_or(0.0).to_radians().sin_cos();
        let (x, y) = e.point(10).unwrap_or_default();
        let many = |code| e.int(code).unwrap_or(1).clamp(1, 1000);
        let (columns, rows) = (many(70), many(71));
        let (across, up) = (e.num(44).unwrap_or(0.0), e.num(45).unwrap_or(0.0));
        for row in 0..rows {
            for column in 0..columns {
                let (dx, dy) = (f64::from(column) * across, f64::from(row) * up);
                let put = Xform {
                    a: sx * cos,
                    b: sx * sin,
                    c: -sy * sin,
                    d: sy * cos,
                    e: x + dx * cos - dy * sin,
                    f: y + dx * sin + dy * cos,
                };
                let from_base = Xform {
                    e: -base.0,
                    f: -base.1,
                    ..Xform::ID
                };
                let at = from_base.then(&put).then(&e.plane()).then(&within.at);
                self.block(e.text(2), at, colour, within.deep);
            }
        }
    }

    fn block(&mut self, name: Option<&str>, at: Xform, colour: [u8; 3], deep: usize) {
        let body = name
            .and_then(|n| self.blocks.get(&n.to_uppercase()))
            .map(|b| b.body);
        if let Some(body) = body
            && deep < DEEPEST
            && at.is_finite()
        {
            let within = Within {
                at,
                colour,
                deep: deep + 1,
            };
            self.draw(body, &within, false);
        }
    }
}

#[cfg(test)]
mod tests;
