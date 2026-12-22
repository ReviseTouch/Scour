//! Reads documents for the service, one at a time, for as long as it is fed:
//! a request on standard input, its answer on standard output. A document
//! that panics a library is answered `Failed`; one that kills the process
//! is the service's to notice, by the pipe closing.

mod confine;

use std::io::{BufReader, BufWriter};

use scour_doctext::{Flow, Format, Text};
use scour_extract::wire::{self, Answer};

fn main() {
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    let mut input = BufReader::new(stdin.lock());
    let mut output = BufWriter::new(stdout.lock());
    // A library's own panic message would go to the service's log as noise.
    std::panic::set_hook(Box::new(|_| {}));
    let _ = confine::confine();
    while let Ok(Some((format, cap, bytes))) = wire::read_request(&mut input) {
        let answer = answer(&format, cap, &bytes);
        if wire::write_answer(&mut output, &answer).is_err() {
            break;
        }
    }
}

fn answer(format: &str, cap: u64, bytes: &[u8]) -> Answer {
    if let Some(extension) = format.strip_prefix(wire::FLOW) {
        return drawn(|| scour_doctext::flow(bytes, extension));
    }
    if let Some(len) = format.strip_prefix(wire::SEEN) {
        let len = len.parse().unwrap_or(bytes.len() as u64);
        return drawn(|| Ok(scour_doctext::seen(bytes, len)));
    }
    let Some(format) = Format::named(format) else {
        return Answer::Failed(format!("no reader for {format}"));
    };
    let cap = usize::try_from(cap).unwrap_or(usize::MAX);
    match std::panic::catch_unwind(|| scour_doctext::text(bytes, format, cap)) {
        Ok(Text::Words(words)) => Answer::Words(words),
        Ok(Text::None) => Answer::NoText,
        Ok(Text::Failed(why)) => Answer::Failed(why),
        Err(_) => Answer::Failed("the reader panicked".into()),
    }
}

/// What `read` draws, as it crosses the pipe.
fn drawn(read: impl FnOnce() -> Result<Flow, String> + std::panic::UnwindSafe) -> Answer {
    match std::panic::catch_unwind(read) {
        Ok(Ok(flow)) => match serde_json::to_string(&flow) {
            Ok(json) => Answer::Flow(json),
            Err(e) => Answer::Failed(e.to_string()),
        },
        Ok(Err(why)) => Answer::Failed(why),
        Err(_) => Answer::Failed("the reader panicked".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_format_and_a_broken_file_are_answered() {
        assert!(matches!(answer("xyz", 10, b""), Answer::Failed(_)));
        assert!(matches!(answer("pdf", 10, b"%PDF-junk"), Answer::Failed(_)));
        assert!(matches!(
            answer("flow:docx", 10, b"PK junk"),
            Answer::Failed(_)
        ));
        assert!(matches!(answer("flow:xlsx", 10, b""), Answer::Failed(_)));
    }

    #[test]
    fn a_file_no_reader_knows_is_answered_with_what_is_in_it() {
        let Answer::Flow(json) = answer("seen:4", 10, b"\0\x01\x02\x03") else {
            panic!("not drawn");
        };
        assert!(json.contains("00 01 02 03"), "{json}");
        // A length that is no number: what was sent is all of it.
        assert!(matches!(answer("seen:?", 10, b"\0"), Answer::Flow(_)));
    }
}
