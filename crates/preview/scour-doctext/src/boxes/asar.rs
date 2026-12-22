//! An Electron program's archive (`.asar`): four lengths, then the files as
//! JSON.

use scour_flow::Flow;
use serde_json::Value;

use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, said};
use crate::program::count;

/// None when it is no such archive, which has no name of its own at its
/// start; within, None when its list is cut short.
pub(super) fn read(b: &Ends) -> Option<Option<Flow>> {
    let word = |n: u64| b.u32(n * 4, Little);
    let len = word(3)? as usize;
    let one = word(0)? == 4 && word(1)? as usize >= len && b.get(16, 10)? == br#"{"files":{"#;
    if !one {
        return None;
    }
    Some(b.get(16, len).and_then(drawn))
}

fn drawn(json: &[u8]) -> Option<Flow> {
    let all: Value = serde_json::from_slice(json).ok()?;
    let mut rows = Vec::new();
    walk(&all, "", 0, &mut rows);
    let mut out = Builder::default();
    out.say_caption(&said("Electron program's files (ASAR)"));
    let mut f = Facts::default();
    count(&mut f, "Files", rows.len());
    f.draw(&mut out);
    super::files(&mut out, &rows);
    Some(out.finish())
}

fn walk(folder: &Value, way: &str, deep: usize, rows: &mut Vec<Vec<String>>) {
    let Some(files) = folder.get("files").and_then(Value::as_object) else {
        return;
    };
    for (name, file) in files {
        if deep > 64 || rows.len() >= super::MOST {
            return;
        }
        let path = if way.is_empty() {
            name.clone()
        } else {
            format!("{way}/{name}")
        };
        if file.get("files").is_some() {
            walk(file, &path, deep + 1, rows);
        } else {
            let size = file.get("size").and_then(Value::as_u64);
            rows.push(vec![
                path,
                size.map(scour_extract::size).unwrap_or_default(),
            ]);
        }
    }
}
