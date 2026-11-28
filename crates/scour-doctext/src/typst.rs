//! A Typst document as a flow: its markup — headings, paragraphs, lists,
//! terms, raw blocks, strong and emphasised words, math as written, links,
//! references — and the element functions a document is made of
//! (`#heading`, `#figure`, `#table`, `#quote`, `#link`, `#footnote`, the
//! containers whose content shows). Typst's code is not run: `#let`,
//! `#set`, `#show`, loops and what they compute are passed over, so what a
//! script would have written is not there.

use scour_flow::Flow;

use crate::build::Builder;
use crate::inline::{MOST_DEPTH, dedent, indent, least_indent};

thread_local! {
    /// Bytes bracket matching may still read: a `[` that never closes is
    /// read to the end from every `#` before it, and this keeps that linear.
    static SCAN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Calls inside calls being parsed now.
    static NESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The document in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let text = uncommented(&text);
    SCAN.set(text.len().saturating_mul(16).max(1 << 20));
    NESTED.set(0);
    let mut t = Typst::default();
    let mut b = Builder::default();
    t.blocks(&text, &mut b);
    t.footnotes(&mut b);
    Ok(b.finish())
}

/// The text without its comments: `// …` to the line's end, `/* … */`
/// nested; not inside raw text, nor `//` in a URL.
fn uncommented(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'`' {
            let n = b[i..].iter().take_while(|&&c| c == b'`').count();
            let fence = &text[i..i + n];
            let end = text[i + n..]
                .find(fence)
                .map_or(text.len(), |k| i + n + k + n);
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        if b[i] == b'\\' && i + 1 < b.len() {
            let n = text[i + 1..].chars().next().map_or(0, char::len_utf8);
            out.push_str(&text[i..i + 1 + n]);
            i += 1 + n;
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') && (i == 0 || b[i - 1] != b':') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        let n = text[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[i..i + n]);
        i += n;
    }
    out
}

/// A value an element function is given.
#[derive(Debug, Clone)]
enum Val {
    Str(String),
    /// `[…]`: markup.
    Content(String),
    Call(Call),
    Other(String),
}

/// A call, `#name(args)[content]`, as written.
#[derive(Debug, Clone, Default)]
struct Call {
    name: String,
    args: Vec<(Option<String>, Val)>,
    bodies: Vec<String>,
}

impl Call {
    fn named(&self, key: &str) -> Option<&Val> {
        self.args
            .iter()
            .find(|(k, _)| k.as_deref() == Some(key))
            .map(|(_, v)| v)
    }

    fn positional(&self) -> impl Iterator<Item = &Val> {
        self.args
            .iter()
            .filter(|(k, _)| k.is_none())
            .map(|(_, v)| v)
    }
}

/// Where what `open` begins at `text`'s start closes: brackets nest,
/// strings and escapes are passed over.
fn balanced(text: &str, open: u8, close: u8) -> Option<usize> {
    let b = text.as_bytes();
    if b.first() != Some(&open) || SCAN.get() == 0 {
        return None;
    }
    let found = balanced_here(text, open, close);
    let read = found.unwrap_or(b.len());
    SCAN.set(SCAN.get().saturating_sub(read));
    found
}

fn balanced_here(text: &str, open: u8, close: u8) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    let content = open == b'[';
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'"' if !content => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'`' if content => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let fence = &text[i..i + n];
                i = text[i + n..].find(fence).map_or(b.len(), |k| i + n + k + n) - 1;
            }
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn ident_len(text: &str) -> usize {
    let mut n = 0;
    for (i, c) in text.char_indices() {
        let ok = if i == 0 {
            c.is_alphabetic() || c == '_'
        } else {
            c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
        };
        if !ok {
            break;
        }
        n = i + c.len_utf8();
    }
    // A path does not end in a dot: `#x.` is `x` and a full stop.
    while n > 0 && text[..n].ends_with(['.', '-']) {
        n -= 1;
    }
    n
}

/// A call at `text`'s start, after its `#`, and its length.
fn call_at(text: &str) -> Option<(usize, Call)> {
    if NESTED.get() >= MOST_DEPTH {
        return None;
    }
    NESTED.set(NESTED.get() + 1);
    let found = call_here(text);
    NESTED.set(NESTED.get() - 1);
    found
}

fn call_here(text: &str) -> Option<(usize, Call)> {
    let n = ident_len(text);
    if n == 0 {
        return None;
    }
    let mut call = Call {
        name: text[..n].to_owned(),
        ..Call::default()
    };
    let mut i = n;
    loop {
        let rest = &text[i..];
        if rest.starts_with('(') {
            let end = balanced(rest, b'(', b')')?;
            call.args = arguments(&rest[1..end - 1]);
            i += end;
        } else if rest.starts_with('[') {
            let end = balanced(rest, b'[', b']')?;
            call.bodies.push(rest[1..end - 1].to_owned());
            i += end;
        } else {
            break;
        }
    }
    Some((i, call))
}

/// A call's arguments, split at top-level commas.
fn arguments(inner: &str) -> Vec<(Option<String>, Val)> {
    let mut parts = Vec::new();
    let b = inner.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        let skip = match b[i] {
            b'(' => balanced(&inner[i..], b'(', b')'),
            b'[' => balanced(&inner[i..], b'[', b']'),
            b'{' => balanced(&inner[i..], b'{', b'}'),
            b'"' => inner[i + 1..].find('"').map(|k| k + 2),
            b',' => {
                parts.push(&inner[start..i]);
                start = i + 1;
                None
            }
            _ => None,
        };
        i += skip.unwrap_or(1);
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let key = ident_len(p);
            if key > 0
                && p[key..].trim_start().starts_with(':')
                && !p[key..].trim_start().starts_with("::")
            {
                let value = p[key..].trim_start()[1..].trim();
                (Some(p[..key].to_owned()), value_of(value))
            } else {
                (None, value_of(p))
            }
        })
        .collect()
}

fn value_of(text: &str) -> Val {
    let t = text.trim();
    if let Some(s) = t.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Val::Str(s.replace("\\\"", "\"").replace("\\n", "\n"));
    }
    if t.starts_with('[') && balanced(t, b'[', b']') == Some(t.len()) {
        return Val::Content(t[1..t.len() - 1].to_owned());
    }
    let t2 = t.strip_prefix('#').unwrap_or(t);
    if let Some((n, call)) = call_at(t2)
        && n == t2.len()
        && (!call.args.is_empty() || !call.bodies.is_empty() || t2.ends_with("()"))
    {
        return Val::Call(call);
    }
    Val::Other(t.to_owned())
}

/// How many columns `columns:` gives: a number, or a tuple of widths.
fn column_count(v: Option<&Val>) -> usize {
    match v {
        Some(Val::Other(o)) if o.starts_with('(') => {
            let inner = &o[1..o.len().saturating_sub(1)];
            inner
                .split(',')
                .filter(|p| !p.trim().is_empty())
                .count()
                .max(1)
        }
        Some(Val::Other(o)) => o.trim().parse().unwrap_or(1),
        _ => 1,
    }
}

/// Code a line opens that writes nothing on the page.
const KEYWORDS: &[&str] = &[
    "let", "set", "show", "import", "include", "if", "for", "while", "return", "context", "break",
    "continue",
];

#[derive(Default)]
struct Typst {
    notes: Vec<String>,
    depth: usize,
}

/// A line that starts a block: a heading, a list item, a term, a fence.
fn block_start(line: &str) -> bool {
    let t = line.trim_start();
    (t.starts_with('=') && t.trim_start_matches('=').starts_with(' '))
        || t.starts_with("- ")
        || t == "-"
        || t.starts_with("+ ")
        || t.starts_with("/ ")
        || t.starts_with("```")
}

impl Typst {
    /// Markup as blocks.
    fn blocks(&mut self, text: &str, b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            b.folded(text);
            return;
        }
        self.depth += 1;
        let lines: Vec<&str> = text.lines().collect();
        let body = dedent(&lines, least_indent(&lines));
        let text = body.join("\n");
        let mut i = 0;
        while i < text.len() && !b.full() {
            let rest = &text[i..];
            let line_end = rest.find('\n').unwrap_or(rest.len());
            let line = &rest[..line_end];
            let t = line.trim();
            if t.is_empty() {
                b.flush();
                i += line_end + 1;
                continue;
            }
            // A heading.
            if let Some(level) = t
                .strip_prefix('=')
                .map(|_| t.chars().take_while(|c| *c == '=').count())
                && t[level..].starts_with(' ')
            {
                b.heading(level.min(6) as u8);
                self.inline(t[level..].trim(), b);
                b.end_heading();
                i += line_end + 1;
                continue;
            }
            // A raw block.
            if t.starts_with("```") {
                let lead = line.len() - line.trim_start().len();
                let n = t.chars().take_while(|c| *c == '`').count();
                let fence = "`".repeat(n);
                let after = &rest[lead + n..];
                let end = after.find(&fence).unwrap_or(after.len());
                let inner = &after[..end];
                let (lang, code) = match inner.split_once('\n') {
                    Some((l, c)) => (l.trim(), c),
                    None => ("", inner),
                };
                if !lang.is_empty() {
                    b.caption(lang);
                }
                b.code_block(code.trim_end_matches(['\n', ' ']));
                i += lead + n + (end + n).min(after.len());
                continue;
            }
            // Lists and terms, by their indent.
            if t.starts_with("- ") || t == "-" || t.starts_with("+ ") || t.starts_with("/ ") {
                i += self.list(&text[i..], b);
                continue;
            }
            // Code that writes nothing.
            if let Some(code) = t.strip_prefix('#') {
                let word = &code[..ident_len(code)];
                if KEYWORDS.contains(&word) || code.starts_with('{') || code.starts_with('(') {
                    let at = i + (line.len() - line.trim_start().len()) + 1;
                    i = at + skip_code(&text[at..]);
                    continue;
                }
                // An element alone on its line, its brackets on over the
                // lines after, is a block.
                let lead = line.len() - line.trim_start().len();
                let from = &text[i + lead + 1..];
                if let Some((n, call)) = call_at(from)
                    && from[n..].lines().next().is_none_or(|l| l.trim().is_empty())
                    && self.block_call(&call, b)
                {
                    i += lead + 1 + n;
                    continue;
                }
            }
            // A paragraph, up to a blank line or a block, its calls whole.
            let end = paragraph_end(&text[i..]);
            b.flush();
            self.inline(&text[i..i + end], b);
            b.flush();
            i += end;
        }
        self.depth -= 1;
    }

    /// A list from `text`'s start, and its length.
    fn list(&mut self, text: &str, b: &mut Builder) -> usize {
        let first = text.lines().next().unwrap_or("");
        let base = indent(first);
        let marker = first.trim_start().chars().next().unwrap_or('-');
        match marker {
            '+' => b.list(Some(1)),
            '-' => b.list(None),
            _ => b.quote(),
        }
        let mut i = 0;
        while i < text.len() && !b.full() {
            let rest = &text[i..];
            let line = rest.lines().next().unwrap_or("");
            let t = line.trim_start();
            if indent(line) != base || !t.starts_with(marker) {
                break;
            }
            // The item's own lines: what is indented past its marker, and
            // blank lines among them.
            let mut end = line.len() + 1;
            loop {
                let more = &rest[end.min(rest.len())..];
                let Some(next) = more.lines().next() else {
                    break;
                };
                if next.trim().is_empty() {
                    let after = &more[(next.len() + 1).min(more.len())..];
                    if after
                        .lines()
                        .next()
                        .is_some_and(|l| indent(l) > base && !l.trim().is_empty())
                    {
                        end += next.len() + 1;
                        continue;
                    }
                    break;
                }
                if indent(next) <= base {
                    break;
                }
                end += next.len() + 1;
            }
            let end = end.min(rest.len());
            let words = &rest[line.len() - t.len() + 1..end.max(line.len() - t.len() + 1)];
            match marker {
                '/' => {
                    // `/ Term: description`
                    let (term, said) = words.split_once(':').unwrap_or((words, ""));
                    b.flush();
                    b.look.bold += 1;
                    self.inline(term.trim(), b);
                    b.look.bold -= 1;
                    b.flush();
                    b.quote();
                    self.blocks(said, b);
                    b.end_quote();
                }
                _ => {
                    b.item();
                    self.blocks(words, b);
                }
            }
            i += end;
            // Blank lines between items keep the list.
            let more = &text[i.min(text.len())..];
            let blanks: usize = more
                .lines()
                .take_while(|l| l.trim().is_empty())
                .map(|l| l.len() + 1)
                .sum();
            let after = &more[blanks.min(more.len())..];
            if after
                .lines()
                .next()
                .is_some_and(|l| indent(l) == base && l.trim_start().starts_with(marker))
            {
                i += blanks;
            } else {
                break;
            }
        }
        match marker {
            '+' | '-' => b.end_list(),
            _ => b.end_quote(),
        }
        i.min(text.len())
    }

    /// An element as a block; false for one that is words in a line.
    fn block_call(&mut self, c: &Call, b: &mut Builder) -> bool {
        let name = c.name.rsplit('.').next().unwrap_or(&c.name);
        match name {
            "heading" => {
                let level = match c.named("level") {
                    Some(Val::Other(l)) => l.parse().unwrap_or(1),
                    _ => 1,
                };
                b.heading(level);
                self.contents_inline(c, b);
                b.end_heading();
            }
            "figure" => {
                for v in c.positional() {
                    self.value_block(v, b);
                }
                for body in &c.bodies {
                    self.blocks(body, b);
                }
                if let Some(v) = c.named("caption") {
                    b.flush();
                    b.look.quiet += 1;
                    self.value_inline(v, b);
                    b.look.quiet -= 1;
                    b.flush();
                }
            }
            "image" => self.picture(c, b),
            "table" | "grid" => self.table(c, b),
            "quote" => {
                b.quote();
                self.contents_block(c, b);
                if let Some(v) = c.named("attribution") {
                    b.flush();
                    b.look.quiet += 1;
                    b.folded("— ");
                    self.value_inline(v, b);
                    b.look.quiet -= 1;
                    b.flush();
                }
                b.end_quote();
            }
            "raw" => {
                if let Some(Val::Str(code)) = c.positional().next() {
                    b.code_block(code);
                }
            }
            "pagebreak" | "colbreak" | "line" | "divider" => b.rule(),
            "outline" | "bibliography" | "v" | "h" | "lorem" | "counter" | "state" | "metadata"
            | "layout" | "hide" | "pad" | "place"
                if c.bodies.is_empty() => {}
            "list" | "enum" => {
                b.list((name == "enum").then_some(1));
                for v in c.positional() {
                    b.item();
                    self.value_block(v, b);
                }
                b.end_list();
            }
            "block" | "box" | "align" | "rect" | "square" | "circle" | "ellipse" | "columns"
            | "stack" | "move" | "scale" | "rotate" | "par" | "pad" | "place" | "text"
            | "smallcaps" | "upper" | "lower" | "emph" | "strong" | "underline" | "strike"
            | "highlight" | "overline" | "terms" | "link" | "footnote" | "cite" | "ref" => {
                if !matches!(
                    name,
                    "block" | "align" | "columns" | "stack" | "rect" | "pad" | "place" | "par"
                ) {
                    return false;
                }
                self.contents_block(c, b);
            }
            _ => {
                if c.bodies.is_empty() && !c.positional().any(|v| matches!(v, Val::Content(_))) {
                    return true;
                }
                self.contents_block(c, b);
            }
        }
        true
    }

    fn picture(&mut self, c: &Call, b: &mut Builder) {
        let path = match c.positional().next() {
            Some(Val::Str(p)) => p.clone(),
            _ => String::new(),
        };
        b.flush();
        b.look.quiet += 1;
        b.words(&format!("🖼 {path}"), false);
        b.look.quiet -= 1;
        b.flush();
    }

    fn table(&mut self, c: &Call, b: &mut Builder) {
        let columns = column_count(c.named("columns"));
        // The cells: content, and the header's cells, `table.header(…)`.
        let mut head: Vec<(Val, usize)> = Vec::new();
        let mut cells: Vec<(Val, usize)> = Vec::new();
        // Trailing content blocks, `#table(columns: 2)[a][b]`, are cells too.
        let given: Vec<Val> = c
            .positional()
            .cloned()
            .chain(c.bodies.iter().cloned().map(Val::Content))
            .collect();
        for v in &given {
            match v {
                Val::Call(inner) if inner.name.ends_with("header") => {
                    head.extend(
                        inner
                            .positional()
                            .cloned()
                            .chain(inner.bodies.iter().cloned().map(Val::Content))
                            .map(cell_of),
                    );
                }
                Val::Call(inner)
                    if inner.name.ends_with("hline") || inner.name.ends_with("vline") => {}
                Val::Other(o) if o.is_empty() || o.starts_with("..") => {}
                v => cells.push(cell_of(v.clone())),
            }
        }
        if (head.is_empty() && cells.is_empty()) || !b.table(Vec::new()) {
            return;
        }
        for (rows, heading) in [(head, true), (cells, false)] {
            let mut at = 0;
            for (v, span) in rows {
                if at == 0 {
                    b.row(heading);
                }
                b.cell();
                b.span(span as u32);
                self.value_inline(&v, b);
                at += span;
                if at >= columns {
                    at = 0;
                }
            }
        }
        b.end_table();
    }

    fn contents_block(&mut self, c: &Call, b: &mut Builder) {
        for v in c.positional() {
            if matches!(v, Val::Content(_) | Val::Call(_)) {
                self.value_block(v, b);
            }
        }
        for body in &c.bodies {
            self.blocks(body, b);
        }
    }

    fn contents_inline(&mut self, c: &Call, b: &mut Builder) {
        for v in c.positional() {
            if matches!(v, Val::Content(_) | Val::Call(_) | Val::Str(_)) {
                self.value_inline(v, b);
            }
        }
        for body in &c.bodies {
            self.inline(body, b);
        }
    }

    fn value_block(&mut self, v: &Val, b: &mut Builder) {
        match v {
            Val::Content(c) => self.blocks(c, b),
            Val::Str(s) => {
                b.flush();
                b.folded(s);
                b.flush();
            }
            Val::Call(c) => {
                if !self.block_call(c, b) {
                    b.flush();
                    self.inline_call(c, b);
                    b.flush();
                }
            }
            Val::Other(_) => {}
        }
    }

    fn value_inline(&mut self, v: &Val, b: &mut Builder) {
        match v {
            Val::Content(c) => self.inline(c, b),
            Val::Str(s) => b.folded(s),
            Val::Call(c) => self.inline_call(c, b),
            Val::Other(_) => {}
        }
    }

    /// An element in a line of words.
    fn inline_call(&mut self, c: &Call, b: &mut Builder) {
        let name = c.name.rsplit('.').next().unwrap_or(&c.name);
        let look = |b: &mut Builder, n: &str, on: bool| {
            let counter = match n {
                "strong" => &mut b.look.bold,
                "emph" => &mut b.look.italic,
                "underline" => &mut b.look.underline,
                "strike" => &mut b.look.strike,
                "link" => &mut b.look.link,
                "raw" => &mut b.look.code,
                _ => return,
            };
            *counter = if on {
                counter.saturating_add(1)
            } else {
                counter.saturating_sub(1)
            };
        };
        match name {
            "link" => {
                look(b, "link", true);
                if c.bodies.is_empty() {
                    if let Some(Val::Str(url)) = c.positional().next() {
                        b.folded(url);
                    }
                } else {
                    for body in &c.bodies {
                        self.inline(body, b);
                    }
                }
                look(b, "link", false);
            }
            "footnote" => {
                let mut words = String::new();
                for body in &c.bodies {
                    words.push_str(body);
                }
                for v in c.positional() {
                    if let Val::Content(s) | Val::Str(s) = v {
                        words.push_str(s);
                    }
                }
                self.notes.push(words.trim().to_owned());
                b.folded(&format!("[{}]", self.notes.len()));
            }
            "cite" | "ref" => {
                if let Some(Val::Other(label)) = c.positional().next() {
                    b.folded(&format!("[{}]", label.trim_matches(['<', '>'])));
                }
            }
            "image" => {
                if let Some(Val::Str(p)) = c.positional().next() {
                    b.folded(&format!("🖼 {p}"));
                }
            }
            "raw" => {
                if let Some(Val::Str(code)) = c.positional().next() {
                    b.words(code, true);
                }
            }
            "h" | "v" | "counter" | "state" | "metadata" | "lorem" | "hide" | "outline"
            | "bibliography" => {}
            "linebreak" => b.words("\n", false),
            _ => {
                look(b, name, true);
                self.contents_inline(c, b);
                look(b, name, false);
            }
        }
    }

    /// Markup words: marks, escapes, raw, math, references and calls.
    fn inline(&mut self, text: &str, b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            b.folded(text);
            return;
        }
        self.depth += 1;
        let mut plain = String::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        let edge = |i: usize| {
            text[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric())
        };
        let after_edge = |i: usize| {
            text[i..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric())
        };
        while i < text.len() {
            let rest = &text[i..];
            let c = rest.chars().next().expect("not at the end");
            match c {
                '\\' => {
                    let next = rest[1..].chars().next();
                    match next {
                        Some(n) if n.is_whitespace() => {
                            // A line break keeps no space before it.
                            plain.truncate(plain.trim_end().len());
                            flush(b, &mut plain);
                            b.words("\n", false);
                            i += 1 + n.len_utf8();
                        }
                        Some('u') if rest[2..].starts_with('{') => {
                            let end = rest.find('}').unwrap_or(rest.len() - 1);
                            if let Some(ch) = u32::from_str_radix(&rest[3..end], 16)
                                .ok()
                                .and_then(char::from_u32)
                            {
                                plain.push(ch);
                            }
                            i += end + 1;
                        }
                        Some(n) => {
                            plain.push(n);
                            i += 1 + n.len_utf8();
                        }
                        None => i += 1,
                    }
                }
                '*' | '_' if (edge(i) || after_edge(i + 1)) => {
                    // A mark toggles; one inside a word is a character.
                    let close = rest[1..].find(c).map(|k| k + 1);
                    match close {
                        Some(k) if k > 1 && after_edge(i + k + 1) => {
                            flush(b, &mut plain);
                            let on = if c == '*' {
                                &mut b.look.bold
                            } else {
                                &mut b.look.italic
                            };
                            *on += 1;
                            self.inline(&rest[1..k], b);
                            let on = if c == '*' {
                                &mut b.look.bold
                            } else {
                                &mut b.look.italic
                            };
                            *on -= 1;
                            i += k + 1;
                        }
                        _ => {
                            plain.push(c);
                            i += 1;
                        }
                    }
                }
                '`' => {
                    let n = rest.chars().take_while(|c| *c == '`').count();
                    let fence = &rest[..n];
                    match rest[n..].find(fence) {
                        Some(end) => {
                            flush(b, &mut plain);
                            let mut code = &rest[n..n + end];
                            if n >= 3 {
                                // ```lang code```
                                code = code
                                    .split_once(char::is_whitespace)
                                    .map_or(code, |(_, c)| c);
                            }
                            b.words(code.trim(), true);
                            i += n + end + n;
                        }
                        None => {
                            plain.push_str(fence);
                            i += n;
                        }
                    }
                }
                '$' => match rest[1..].find('$') {
                    Some(end) => {
                        flush(b, &mut plain);
                        b.look.italic += 1;
                        b.folded(rest[1..1 + end].trim());
                        b.look.italic -= 1;
                        i += end + 2;
                    }
                    None => {
                        plain.push('$');
                        i += 1;
                    }
                },
                '<' if ident_len(&rest[1..]) > 0
                    && rest[1 + ident_len(&rest[1..])..].starts_with('>') =>
                {
                    i += ident_len(&rest[1..]) + 2;
                }
                '@' if edge(i) && ident_len(&rest[1..]) > 0 => {
                    let n = ident_len(&rest[1..]);
                    flush(b, &mut plain);
                    let label = &rest[1..1 + n];
                    let after = &rest[1 + n..];
                    b.look.link += 1;
                    match balanced(after, b'[', b']') {
                        Some(end) => {
                            self.inline(&after[1..end - 1], b);
                            i += 1 + n + end;
                        }
                        None => {
                            b.folded(label);
                            i += 1 + n;
                        }
                    }
                    b.look.link -= 1;
                }
                '#' => {
                    let code = &rest[1..];
                    let word = &code[..ident_len(code)];
                    if KEYWORDS.contains(&word) || code.starts_with('{') || code.starts_with('(') {
                        i += 1 + skip_code(code);
                        continue;
                    }
                    match call_at(code) {
                        Some((n, call)) => {
                            flush(b, &mut plain);
                            self.inline_call(&call, b);
                            i += 1 + n;
                        }
                        None => {
                            plain.push('#');
                            i += 1;
                        }
                    }
                }
                '~' => {
                    plain.push('\u{a0}');
                    i += 1;
                }
                '-' if rest.starts_with("---") => {
                    plain.push('—');
                    i += 3;
                }
                '-' if rest.starts_with("--") => {
                    plain.push('–');
                    i += 2;
                }
                '-' if rest.starts_with("-?") => i += 2,
                '.' if rest.starts_with("...") => {
                    plain.push('…');
                    i += 3;
                }
                'h' if edge(i) && (rest.starts_with("https://") || rest.starts_with("http://")) => {
                    let end = rest
                        .find(|c: char| c.is_whitespace() || "<>\"[]()".contains(c))
                        .unwrap_or(rest.len());
                    let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                    flush(b, &mut plain);
                    b.look.link += 1;
                    b.folded(url);
                    b.look.link -= 1;
                    i += url.len();
                }
                _ => {
                    plain.push(c);
                    i += c.len_utf8();
                }
            }
            let _ = bytes;
        }
        flush(b, &mut plain);
        self.depth -= 1;
    }

    fn footnotes(&mut self, b: &mut Builder) {
        if self.notes.is_empty() {
            return;
        }
        b.rule();
        b.look.quiet += 1;
        let notes = std::mem::take(&mut self.notes);
        for (n, note) in notes.iter().enumerate() {
            b.flush();
            b.folded(&format!("[{}] ", n + 1));
            self.inline(note, b);
            b.flush();
        }
        b.look.quiet -= 1;
    }
}

/// A cell and the columns it covers: `table.cell(colspan: 2)[…]`.
fn cell_of(v: Val) -> (Val, usize) {
    match &v {
        Val::Call(c) if c.name.ends_with("cell") => {
            let span = match c.named("colspan") {
                Some(Val::Other(n)) => n.parse().unwrap_or(1),
                _ => 1,
            };
            let body = c
                .bodies
                .first()
                .cloned()
                .map(Val::Content)
                .or_else(|| c.positional().next().cloned())
                .unwrap_or(Val::Other(String::new()));
            (body, span)
        }
        _ => (v, 1),
    }
}

fn flush(b: &mut Builder, plain: &mut String) {
    if !plain.is_empty() {
        b.folded(plain);
        plain.clear();
    }
}

/// Code after a `#` that writes nothing: to the line's end, and on over
/// whatever brackets it opened there.
fn skip_code(text: &str) -> usize {
    let mut i = 0;
    let b = text.as_bytes();
    while i < b.len() {
        match b[i] {
            b'\n' => return i,
            b'(' => i += balanced(&text[i..], b'(', b')').unwrap_or(b.len() - i),
            b'[' => i += balanced(&text[i..], b'[', b']').unwrap_or(b.len() - i),
            b'{' => i += balanced(&text[i..], b'{', b'}').unwrap_or(b.len() - i),
            b'"' => i += text[i + 1..].find('"').map_or(b.len() - i, |k| k + 2),
            _ => i += 1,
        }
    }
    b.len()
}

/// Where a paragraph from `text`'s start ends: at a blank line or a line
/// that starts a block, a call's brackets taken whole.
fn paragraph_end(text: &str) -> usize {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'#' => {
                if let Some((n, _)) = call_at(&text[i + 1..]) {
                    i += 1 + n;
                    continue;
                }
                i += 1;
            }
            b'\\' => i += 2,
            b'`' => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let fence = &text[i..i + n];
                i = text[i + n..].find(fence).map_or(b.len(), |k| i + n + k + n);
            }
            b'\n' => {
                let next = text[i + 1..].lines().next().unwrap_or("");
                if next.trim().is_empty() || block_start(next) {
                    return i;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_flow::{Block, Para};

    fn paras(flow: &Flow) -> Vec<&Para> {
        flow.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    fn texts(flow: &Flow) -> Vec<String> {
        paras(flow).iter().map(|p| p.text()).collect()
    }

    #[test]
    fn markup_and_elements() {
        let typ = "#set page(width: 10cm)\n#let x = (\n  a: 1,\n)\n// yorum\n= Başlık\n\
                   Bir *kalın* _eğik_ `kod` $x^2$ https://x.org #link(\"https://y\")[bağ] @ref \
                   snake_case ve\\* yıldız.#footnote[Not.] \\\nkırık -- son.\n\n\
                   - bir\n  - alt\n- iki\n\n+ ilk\n+ ikinci\n\n/ Terim: Tanım.\n\n\
                   ```rust\nfn main() {}\n```\n\n#figure(image(\"x.png\"), caption: [Şekil.])\n\n\
                   #table(columns: 2, table.header[Ad][Sayı], [elma], [3])\n\n#quote(attribution: [Ada])[Söz.]\n";
        let flow = flow(typ.as_bytes()).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!((p[0].heading, all[0].as_str()), (1, "Başlık"));
        assert_eq!(
            all[1],
            "Bir kalın eğik kod x^2 https://x.org bağ ref snake_case ve* yıldız.[1]\nkırık – son."
        );
        let runs = &p[1].runs;
        assert!(runs.iter().any(|r| r.bold && r.text == "kalın"));
        assert!(runs.iter().any(|r| r.italic && r.text == "eğik"));
        assert!(runs.iter().any(|r| r.code && r.text == "kod"));
        assert!(runs.iter().any(|r| r.underline && r.text == "bağ"));
        assert_eq!((p[2].mark.as_str(), all[2].as_str()), ("•", "bir"));
        assert_eq!((p[3].mark.as_str(), all[3].as_str()), ("◦", "alt"));
        assert_eq!((p[4].mark.as_str(), all[4].as_str()), ("•", "iki"));
        assert_eq!((p[5].mark.as_str(), all[5].as_str()), ("1.", "ilk"));
        assert!(p[7].runs[0].bold && all[7] == "Terim");
        assert_eq!(all[8], "Tanım.");
        assert_eq!(all[9], "rust");
        assert!(p[10].runs[0].code && all[10] == "fn main() {}");
        assert_eq!(all[11], "🖼 x.png");
        assert_eq!(all[12], "Şekil.");
        let table = flow
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert!(table.rows[0].head && !table.rows[1].head);
        assert_eq!(table.rows[1].cells[1].paras[0].text(), "3");
        assert!(all.iter().any(|t| t == "Söz."));
        assert!(all.iter().any(|t| t == "— Ada"));
        assert!(
            !all.iter()
                .any(|t| t.contains("yorum") || t.contains("width"))
        );
        assert_eq!(all.last().unwrap(), "[1] Not.");
    }
}
