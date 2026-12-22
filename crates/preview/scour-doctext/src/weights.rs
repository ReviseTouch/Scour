//! A trained model's file: its layers by name, shape and kind of number, and
//! what it says of itself. Its numbers are not read. `.safetensors` and
//! `.gguf` say all this at their start, `.onnx` through the whole of it.

mod gguf;
mod onnx;

use scour_flow::{Align, Flow, Said};

use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, listed, said};
use crate::program::{count, title};

/// Layers read at most.
const MOST: usize = 20_000;

/// One layer: its name, how many a side, and how a number is kept.
struct Layer {
    name: String,
    shape: Vec<u64>,
    kind: String,
}

#[derive(Default)]
struct Model {
    name: String,
    facts: Facts,
    layers: Vec<Layer>,
}

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let (what, model) = if b.head().starts_with(b"GGUF") {
        (said("Language model (GGUF)"), gguf::read(b))
    } else if let Some(model) = safetensors(b) {
        (said("Model weights (safetensors)"), Some(model))
    } else {
        (said("Neural network (ONNX)"), Some(onnx::read(b)?))
    };
    Some(
        model
            .map(|m| drawn(m, &what))
            .ok_or_else(|| "its head is cut short".into()),
    )
}

fn drawn(mut m: Model, what: &Said) -> Flow {
    let mut out = Builder::default();
    title(&mut out, &m.name, what);
    let numbers: u64 = m
        .layers
        .iter()
        .map(|l| l.shape.iter().fold(1u64, |n, &s| n.saturating_mul(s)))
        .fold(0, u64::saturating_add);
    count(&mut m.facts, "Parameters", numbers as usize);
    count(&mut m.facts, "Layers", m.layers.len());
    m.facts.draw(&mut out);
    if !m.layers.is_empty() {
        out.part("Layers");
        let rows: Vec<Vec<String>> = m
            .layers
            .into_iter()
            .map(|l| {
                let shape: Vec<String> = l.shape.iter().map(u64::to_string).collect();
                vec![l.name, shape.join(" × "), l.kind]
            })
            .collect();
        let aligns = vec![Align::Left, Align::Left, Align::Left];
        listed(&mut out, &["Name", "Shape", "Kind"], aligns, &rows);
    }
    out.finish()
}

/// A length, then that much JSON: each layer by its name.
fn safetensors(b: &Ends) -> Option<Model> {
    let len = usize::try_from(b.u64(0, Little)?).ok()?;
    let head = b.head().get(8..8usize.checked_add(len)?)?;
    if head.first() != Some(&b'{') {
        return None;
    }
    let all: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(head).ok()?;
    let mut m = Model::default();
    // Its layers in the order they lie in the file.
    let mut placed = Vec::new();
    for (name, v) in &all {
        if name == "__metadata__" {
            let notes: Vec<String> = v
                .as_object()?
                .iter()
                .filter_map(|(key, value)| Some(format!("{key}: {}", value.as_str()?)))
                .filter(|note| note.len() < 500)
                .collect();
            m.facts.put("Notes", notes.join("\n"));
            continue;
        }
        let at = v.get("data_offsets")?.get(0)?.as_u64()?;
        let shape = v.get("shape")?.as_array()?;
        placed.push((
            at,
            Layer {
                name: name.clone(),
                shape: shape.iter().filter_map(serde_json::Value::as_u64).collect(),
                kind: v.get("dtype")?.as_str()?.to_owned(),
            },
        ));
    }
    placed.sort_by_key(|p| p.0);
    m.layers = placed.into_iter().map(|p| p.1).take(MOST).collect();
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(b: &[u8]) -> Option<String> {
        flow(&Ends::whole(b)).map(|f| f.unwrap().bounded().text())
    }

    #[test]
    fn safetensors_lists_its_layers_as_they_lie() {
        let head = r#"{"b.weight":{"dtype":"F16","shape":[2,3],"data_offsets":[4,16]},"a.bias":{"dtype":"F32","shape":[1000],"data_offsets":[0,4]},"__metadata__":{"format":"pt"}}"#;
        let b = [
            &(head.len() as u64).to_le_bytes(),
            head.as_bytes(),
            &[0; 16],
        ]
        .concat();
        let t = shown(&b).unwrap();
        assert!(
            t.contains("Notes\nformat: pt\n") && t.contains("Parameters\n1,006\nLayers\n2"),
            "{t}"
        );
        assert!(t.contains("a.bias\n1000\nF32\nb.weight\n2 × 3\nF16"), "{t}");
        assert!(shown(b"\x02\0\0\0\0\0\0\0[]").is_none());
    }

    #[test]
    fn gguf_says_what_the_model_is() {
        let text = |s: &str| [&(s.len() as u64).to_le_bytes(), s.as_bytes()].concat();
        let mut b = b"GGUF\x03\0\0\0".to_vec();
        b.extend(1u64.to_le_bytes());
        b.extend(3u64.to_le_bytes());
        for (key, kind, value) in [
            ("general.name", 8u32, text("Küçük Model")),
            (
                "tokenizer.ggml.tokens",
                9,
                [
                    &8u32.to_le_bytes()[..],
                    &2u64.to_le_bytes(),
                    &text("a"),
                    &text("b"),
                ]
                .concat(),
            ),
            ("llama.context_length", 4, 4096u32.to_le_bytes().to_vec()),
        ] {
            b.extend(text(key));
            b.extend(kind.to_le_bytes());
            b.extend(value);
        }
        b.extend(text("blk.0.attn_q.weight"));
        b.extend(2u32.to_le_bytes());
        b.extend(64u64.to_le_bytes());
        b.extend(32u64.to_le_bytes());
        b.extend(12u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        let t = shown(&b).unwrap();
        assert!(t.starts_with("Küçük Model\nLanguage model (GGUF)\n"), "{t}");
        assert!(t.contains("4096") && t.contains("Parameters\n2,048"), "{t}");
        assert!(t.contains("blk.0.attn_q.weight\n64 × 32\nQ4_K"), "{t}");
        assert!(flow(&Ends::whole(&b[..40])).unwrap().is_err());
    }
}
