//! A network as ONNX keeps it, a message of protocol buffers: who made it,
//! what goes in and comes out, and the steps between.

use std::collections::HashMap;

use super::{Layer, MOST, Model};
use crate::ends::Ends;
use crate::program::count;

/// A field's value: a number, or bytes.
enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

struct Message<'a>(&'a [u8]);

impl Message<'_> {
    fn number(&mut self) -> Option<u64> {
        let mut out = 0;
        for shift in (0..64).step_by(7) {
            let (&c, rest) = self.0.split_first()?;
            self.0 = rest;
            out |= u64::from(c & 0x7f) << shift;
            if c & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }
}

impl<'a> Iterator for Message<'a> {
    type Item = (u64, Field<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let key = self.number()?;
        let field = match key & 7 {
            0 => Field::Number(self.number()?),
            1 | 5 => {
                let (_, rest) = self.0.split_at_checked(if key & 7 == 1 { 8 } else { 4 })?;
                self.0 = rest;
                Field::Number(0)
            }
            2 => {
                // One cut short is read as far as it goes.
                let len = usize::try_from(self.number()?).ok()?.min(self.0.len());
                let (out, rest) = self.0.split_at(len);
                self.0 = rest;
                Field::Bytes(out)
            }
            _ => return None,
        };
        (key >> 3 > 0).then_some((key >> 3, field))
    }
}

/// How a number is kept, by ONNX's own numbers.
const KINDS: &[&str] = &[
    "",
    "float32",
    "uint8",
    "int8",
    "uint16",
    "int16",
    "int32",
    "int64",
    "string",
    "bool",
    "float16",
    "float64",
    "uint32",
    "uint64",
    "complex64",
    "complex128",
    "bfloat16",
];

fn kind(n: u64) -> String {
    KINDS.get(n as usize).copied().unwrap_or("?").to_owned()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// None when it is no such message: nothing at its start says that it is.
pub(super) fn read(b: &Ends) -> Option<Model> {
    // Its version first, a small number; then who wrote it or the graph.
    if !matches!(
        b.head(),
        [0x08, 1..=30, 0x12 | 0x3a | 0x42 | 0x1a | 0x22, ..]
    ) {
        return None;
    }
    let mut m = Model::default();
    let mut graph = None;
    let (mut by, mut version) = (String::new(), String::new());
    for (n, field) in Message(b.head()) {
        match (n, field) {
            (2, Field::Bytes(v)) => by = text(v),
            (3, Field::Bytes(v)) => by = format!("{by} {}", text(v)),
            (7, Field::Bytes(v)) => graph = Some(v),
            (8, Field::Bytes(v)) => {
                for (n, field) in Message(v) {
                    if let (2, Field::Number(n)) = (n, field) {
                        version = n.to_string();
                    }
                }
            }
            _ => {}
        }
    }
    let graph = graph?;
    m.facts.put("Made with", by.trim());
    m.facts.put("Operations' version", version);
    let mut steps: HashMap<String, usize> = HashMap::new();
    let (mut inside, mut to, mut from) = (Vec::new(), Vec::new(), Vec::new());
    for (n, field) in Message(graph) {
        let Field::Bytes(v) = field else { continue };
        match n {
            1 => {
                let step = Message(v).find_map(|f| match f {
                    (4, Field::Bytes(v)) => Some(text(v)),
                    _ => None,
                });
                *steps.entry(step.unwrap_or_default()).or_default() += 1;
            }
            2 => m.name = text(v),
            5 if inside.len() < MOST => inside.extend(kept(v)),
            11 => to.push(end(v)),
            12 => from.push(end(v)),
            _ => {}
        }
    }
    // What is kept in it may be listed among what goes in too.
    to.retain(|e| !inside.iter().any(|l| l.name == e.0));
    let ends = |v: Vec<(String, String)>| -> String {
        let lines: Vec<String> = v.into_iter().map(|(n, s)| format!("{n}: {s}")).collect();
        lines.join("\n")
    };
    m.facts.put("Goes in", ends(to));
    m.facts.put("Comes out", ends(from));
    count(&mut m.facts, "Steps", steps.values().sum());
    let mut most: Vec<(String, usize)> = steps.into_iter().collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let most: Vec<String> = most
        .into_iter()
        .take(12)
        .map(|(name, n)| format!("{name} × {n}"))
        .collect();
    m.facts.put("Kinds of step", most.join(", "));
    m.layers = inside;
    Some(m)
}

/// Numbers kept in the network: their name, shape and kind.
fn kept(b: &[u8]) -> Option<Layer> {
    let mut out = Layer {
        name: String::new(),
        shape: Vec::new(),
        kind: String::new(),
    };
    for (n, field) in Message(b) {
        match (n, field) {
            (1, Field::Number(v)) => out.shape.push(v),
            // Its sides packed as one.
            (1, Field::Bytes(v)) => {
                let mut sides = Message(v);
                while let Some(side) = sides.number() {
                    out.shape.push(side);
                }
            }
            (2, Field::Number(v)) => out.kind = kind(v),
            (8, Field::Bytes(v)) => out.name = text(v),
            _ => {}
        }
    }
    (!out.name.is_empty()).then_some(out)
}

/// What goes in or comes out: its name, and its kind and shape.
fn end(b: &[u8]) -> (String, String) {
    let (mut name, mut what) = (String::new(), String::new());
    let mut sides: Vec<String> = Vec::new();
    for (n, field) in Message(b) {
        match (n, field) {
            (1, Field::Bytes(v)) => name = text(v),
            (2, Field::Bytes(v)) => {
                let Some((1, Field::Bytes(tensor))) = Message(v).next() else {
                    continue;
                };
                for (n, field) in Message(tensor) {
                    match (n, field) {
                        (1, Field::Number(v)) => what = kind(v),
                        (2, Field::Bytes(shape)) => sides.extend(Message(shape).map(side)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (
        name,
        format!("{what} {}", sides.join(" × ")).trim().to_owned(),
    )
}

/// A side by its length, or by the name of one not known yet.
fn side((_, field): (u64, Field)) -> String {
    let Field::Bytes(v) = field else {
        return "?".into();
    };
    match Message(v).next() {
        Some((1, Field::Number(n))) => n.to_string(),
        Some((2, Field::Bytes(name))) => text(name),
        _ => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: u8, v: &[u8]) -> Vec<u8> {
        [&[n << 3 | 2, v.len() as u8], v].concat()
    }

    #[test]
    fn a_network_says_what_goes_in_and_out() {
        let end = |name: &str, side: &[u8]| {
            let shape = field(1, side);
            let tensor = [&[8u8, 1][..], &field(2, &shape)].concat();
            [field(1, name.as_bytes()), field(2, &field(1, &tensor))].concat()
        };
        let graph = [
            field(1, &field(4, b"Conv")),
            field(1, &field(4, b"Relu")),
            field(1, &field(4, b"Conv")),
            field(2, b"ag"),
            field(5, &[&[8, 3, 8, 4, 16, 1][..], &field(8, b"w")].concat()),
            field(11, &end("resim", &[8, 7])),
            field(12, &end("puan", &field(2, b"n"))),
        ]
        .concat();
        let b = [
            &[8u8, 9][..],
            &field(2, b"pytorch"),
            &field(7, &graph),
            &field(8, &[16, 17]),
        ]
        .concat();
        let m = read(&Ends::whole(&b)).unwrap();
        assert_eq!((m.name.as_str(), m.layers.len()), ("ag", 1));
        assert_eq!(m.layers[0].shape, [3, 4]);
        let t = super::super::drawn(m, &crate::facts::said("Neural network (ONNX)"))
            .bounded()
            .text();
        assert!(
            t.contains("resim: float32 7") && t.contains("puan: float32 n"),
            "{t}"
        );
        assert!(
            t.contains("Conv × 2, Relu × 1") && t.contains("pytorch"),
            "{t}"
        );
        assert!(read(&Ends::whole(b"\x08\x01\x12")).is_none());
    }
}
