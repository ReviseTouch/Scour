//! A search engine's suggestions, read from its answer.

/// The suggestions in an OpenSearch answer, `["words", ["…", …], …]`: the
/// typed words themselves and repeats left out, at most `most`. Anything
/// else read is no suggestion.
pub fn suggestions(answer: &[u8], typed: &str, most: usize) -> Vec<String> {
    let Ok(serde_json::Value::Array(parts)) = serde_json::from_slice(answer) else {
        return Vec::new();
    };
    let Some(serde_json::Value::Array(list)) = parts.get(1) else {
        return Vec::new();
    };
    let typed = typed.trim().to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for s in list.iter().filter_map(|v| v.as_str()).map(str::trim) {
        let folded = s.to_lowercase();
        if s.is_empty() || folded == typed || out.iter().any(|o| o.to_lowercase() == folded) {
            continue;
        }
        out.push(s.to_owned());
        if out.len() == most {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opensearch_answer_reads_as_its_suggestions() {
        let answer = r#"["hava",["hava","hava durumu","Hava Durumu","hava durumu istanbul"],[],{"google:x":1}]"#;
        assert_eq!(
            suggestions(answer.as_bytes(), "Hava", 5),
            ["hava durumu", "hava durumu istanbul"]
        );
        assert_eq!(suggestions(answer.as_bytes(), "hava", 1), ["hava durumu"]);
        assert!(suggestions(b"<html>", "x", 5).is_empty());
        assert!(suggestions(br#"{"a":1}"#, "x", 5).is_empty());
    }
}
