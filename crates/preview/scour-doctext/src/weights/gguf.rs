//! llama.cpp's model file: a list of keys and values, then the layers.

use super::{Layer, MOST, Model};
use crate::ends::{Ends, Order::Little};
use crate::program::count;

/// How a number is kept, by its number in ggml.
const KINDS: &[&str] = &[
    "F32", "F16", "Q4_0", "Q4_1", "", "", "Q5_0", "Q5_1", "Q8_0", "Q8_1", "Q2_K", "Q3_K", "Q4_K",
    "Q5_K", "Q6_K", "Q8_K", "IQ2_XXS", "IQ2_XS", "IQ3_XXS", "IQ1_S", "IQ4_NL", "IQ3_S", "IQ2_S",
    "IQ2_M", "I8", "I16", "I32", "I64", "F64", "IQ1_M", "BF16",
];

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (out, rest) = self.b.split_at_checked(n)?;
        self.b = rest;
        Some(out)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<String> {
        let len = usize::try_from(self.u64()?).ok()?;
        Some(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    /// A value of `kind` as text; a list by how many there are in it.
    fn value(&mut self, kind: u32) -> Option<String> {
        Some(match kind {
            0 => self.take(1)?[0].to_string(),
            1 => (self.take(1)?[0] as i8).to_string(),
            2 => u16::from_le_bytes(self.take(2)?.try_into().ok()?).to_string(),
            3 => i16::from_le_bytes(self.take(2)?.try_into().ok()?).to_string(),
            4 => self.u32()?.to_string(),
            5 => (self.u32()? as i32).to_string(),
            6 => f32::from_bits(self.u32()?).to_string(),
            7 => (self.take(1)?[0] != 0).to_string(),
            8 => self.text()?,
            9 => {
                let (kind, len) = (self.u32()?, self.u64()?);
                let wide = [1, 1, 2, 2, 4, 4, 4, 1, 0, 0, 8, 8, 8].get(kind as usize)?;
                match (kind, wide) {
                    (8, _) => {
                        for _ in 0..len {
                            let n = usize::try_from(self.u64()?).ok()?;
                            self.take(n)?;
                        }
                    }
                    (_, 0) => return None,
                    _ => {
                        self.take(usize::try_from(len.checked_mul(*wide)?).ok()?)?;
                    }
                }
                format!("[{len}]")
            }
            10 => self.u64()?.to_string(),
            11 => (self.u64()? as i64).to_string(),
            12 => f64::from_bits(self.u64()?).to_string(),
            _ => return None,
        })
    }
}

pub(super) fn read(b: &Ends) -> Option<Model> {
    if b.u32(4, Little)? < 2 {
        return None;
    }
    let mut r = Reader {
        b: b.head().get(8..)?,
    };
    let (layers, keys) = (r.u64()?, r.u64()?);
    let mut m = Model::default();
    for _ in 0..keys.min(10_000) {
        let key = r.text()?;
        let kind = r.u32()?;
        let value = r.value(kind)?;
        match key.as_str() {
            "general.name" => m.name = value,
            "general.architecture" => m.facts.put("Architecture", value),
            "general.license" => m.facts.put("Licence", value),
            "general.author" | "general.organization" => m.facts.put("Made by", value),
            "general.size_label" => m.facts.put("Size", value),
            "tokenizer.ggml.tokens" => {
                let words = value.trim_matches(['[', ']']).parse().unwrap_or(0);
                count(&mut m.facts, "Words it knows", words);
            }
            k if k.ends_with(".context_length") => m.facts.put("Reads at once", value),
            k if k.ends_with(".block_count") => m.facts.put("Blocks", value),
            k if k.ends_with(".embedding_length") => m.facts.put("Width", value),
            _ => {}
        }
    }
    for _ in 0..layers.min(MOST as u64) {
        // As far as what is here goes.
        let Some(layer) = layer(&mut r) else { break };
        m.layers.push(layer);
    }
    Some(m)
}

fn layer(r: &mut Reader) -> Option<Layer> {
    let name = r.text()?;
    let sides = r.u32()?.min(8);
    let shape = (0..sides).map(|_| r.u64()).collect::<Option<_>>()?;
    let kind = r.u32()? as usize;
    r.u64()?;
    let kind = KINDS.get(kind).filter(|k| !k.is_empty());
    Some(Layer {
        name,
        shape,
        kind: kind.map_or_else(|| "?".to_owned(), |k| (*k).to_owned()),
    })
}
