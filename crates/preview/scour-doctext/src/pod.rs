//! Perl's Plain Old Documentation as a flow, read as `perlpod` describes
//! it: what comes before the first command and after a `=cut` is code and
//! not shown; headings, `=over` lists of bullets, numbers or terms (and an
//! `=over` with no items, a quote), verbatim paragraphs — one with blank
//! lines between it and the next is still one — `=begin`/`=for` regions
//! (`:name` ones read as POD, `html` ones drawn, others passed over), and
//! the formatting codes, nested, with `<< … >>` delimiters.

use scour_flow::Flow;

use crate::build::Builder;
use crate::inline::MOST_DEPTH;

/// The document in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().collect();
    let mut pod = Pod::default();
    let mut b = Builder::default();
    pod.read(&paragraphs(&lines), &mut b);
    pod.close_all(&mut b);
    Ok(b.finish())
}

/// A paragraph: its lines, and the blank lines before it (a verbatim one
/// keeps them).
struct Paragraph<'a> {
    lines: Vec<&'a str>,
    blanks: usize,
}

/// POD's paragraphs: lines between blank ones, white space alone being blank.
fn paragraphs<'a>(lines: &[&'a str]) -> Vec<Paragraph<'a>> {
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut blanks = 0;
    for line in lines {
        if line.trim().is_empty() {
            if !current.is_empty() {
                out.push(Paragraph {
                    lines: std::mem::take(&mut current),
                    blanks,
                });
                blanks = 0;
            }
            blanks += 1;
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        out.push(Paragraph {
            lines: current,
            blanks,
        });
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bullets,
    Numbers,
    Terms,
    /// No item yet: a quote, if none comes.
    Unknown,
    /// Words came before any item: an indented block.
    Quote,
}

#[derive(Default)]
struct Pod {
    /// Inside POD, not in the code around it.
    on: bool,
    overs: Vec<Kind>,
    /// A term's body is open, in a quote under it.
    term_open: Vec<bool>,
    depth: usize,
}

/// A command paragraph, `=head1 Words`: its name and its words.
fn command<'a>(p: &Paragraph<'a>) -> Option<(&'a str, String)> {
    let first = p.lines.first()?;
    let rest = first.strip_prefix('=')?;
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let mut words = rest[end..].trim().to_owned();
    for line in &p.lines[1..] {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(line.trim());
    }
    Some((&rest[..end], words))
}

impl Pod {
    fn read(&mut self, paras: &[Paragraph<'_>], b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            return;
        }
        self.depth += 1;
        let mut i = 0;
        while i < paras.len() && !b.full() {
            let p = &paras[i];
            i += 1;
            if let Some((name, words)) = command(p) {
                if name == "cut" {
                    self.on = false;
                    continue;
                }
                self.on = true;
                i = self.command(name, &words, paras, i, b);
                continue;
            }
            if !self.on {
                continue;
            }
            // An `=over` whose first words are not an item's is a quote.
            if let Some(top) = self.overs.last_mut()
                && *top == Kind::Unknown
            {
                *top = Kind::Quote;
                b.quote();
            }
            // A verbatim paragraph, and those after it, blank lines and all.
            if p.lines[0].starts_with([' ', '\t']) {
                let mut code: Vec<String> = p.lines.iter().map(|l| (*l).to_owned()).collect();
                while let Some(next) = paras.get(i)
                    && next.lines[0].starts_with([' ', '\t'])
                {
                    code.extend(std::iter::repeat_n(String::new(), next.blanks));
                    code.extend(next.lines.iter().map(|l| (*l).to_owned()));
                    i += 1;
                }
                let refs: Vec<&str> = code.iter().map(String::as_str).collect();
                let lead = crate::inline::least_indent(&refs);
                b.code_block(&crate::inline::dedent(&refs, lead).join("\n"));
                continue;
            }
            b.flush();
            self.codes(&p.lines.join(" "), b);
            b.flush();
        }
        self.depth -= 1;
    }

    fn command(
        &mut self,
        name: &str,
        words: &str,
        paras: &[Paragraph<'_>],
        mut i: usize,
        b: &mut Builder,
    ) -> usize {
        match name {
            "head1" | "head2" | "head3" | "head4" | "head5" | "head6" => {
                let level = name[4..].parse().unwrap_or(1);
                b.heading(level);
                self.codes(words, b);
                b.end_heading();
            }
            "over" => {
                b.flush();
                self.overs.push(Kind::Unknown);
                self.term_open.push(false);
            }
            "item" => self.item(words, b),
            "back" => self.back(b),
            "begin" => {
                let format = words.split_whitespace().next().unwrap_or("");
                let start = i;
                while let Some(p) = paras.get(i) {
                    i += 1;
                    if command(p).is_some_and(|(n, w)| {
                        n == "end" && w.split_whitespace().next() == Some(format)
                    }) {
                        break;
                    }
                }
                let end = if i > start { i - 1 } else { i };
                let inner = &paras[start..end.max(start)];
                self.region(format, inner, b);
            }
            "for" => {
                let (format, rest) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
                let p = Paragraph {
                    lines: vec![rest],
                    blanks: 0,
                };
                self.region(format, std::slice::from_ref(&p), b);
            }
            _ => {}
        }
        i
    }

    /// A `=begin` or `=for` region: `:name` is POD, `html` is drawn.
    fn region(&mut self, format: &str, inner: &[Paragraph<'_>], b: &mut Builder) {
        if format.starts_with(':') {
            let on = self.on;
            self.read(inner, b);
            self.on = on;
        } else if format.eq_ignore_ascii_case("html") {
            let html: Vec<String> = inner.iter().map(|p| p.lines.join("\n")).collect();
            crate::html::read(&html.join("\n\n"), b, &mut |_| None);
        }
    }

    fn item(&mut self, words: &str, b: &mut Builder) {
        b.flush();
        let marker = words.split_whitespace().next().unwrap_or("");
        let numbered = marker.trim_end_matches('.').parse::<u64>().ok();
        let kind = if marker.is_empty() || marker == "*" {
            Kind::Bullets
        } else if numbered.is_some() {
            Kind::Numbers
        } else {
            Kind::Terms
        };
        if self.overs.is_empty() {
            self.overs.push(Kind::Unknown);
            self.term_open.push(false);
        }
        let at = self.overs.len() - 1;
        if self.overs[at] == Kind::Unknown {
            self.overs[at] = kind;
            match kind {
                Kind::Bullets => b.list(None),
                Kind::Numbers => b.list(numbered),
                _ => {}
            }
        }
        match self.overs[at] {
            Kind::Bullets | Kind::Numbers => {
                b.item();
                // `=item * words`: the words are the item's first paragraph.
                let rest = match kind {
                    Kind::Terms => words,
                    _ => words[marker.len()..].trim_start(),
                };
                if !rest.is_empty() {
                    self.codes(rest, b);
                    b.flush();
                }
            }
            _ => {
                if self.term_open[at] {
                    b.end_quote();
                }
                b.look.bold += 1;
                self.codes(words, b);
                b.look.bold -= 1;
                b.flush();
                b.quote();
                self.term_open[at] = true;
            }
        }
    }

    fn back(&mut self, b: &mut Builder) {
        b.flush();
        let Some(kind) = self.overs.pop() else { return };
        let open = self.term_open.pop().unwrap_or(false);
        match kind {
            Kind::Bullets | Kind::Numbers => b.end_list(),
            Kind::Terms if open => b.end_quote(),
            Kind::Quote => b.end_quote(),
            _ => {}
        }
    }

    fn close_all(&mut self, b: &mut Builder) {
        while !self.overs.is_empty() {
            self.back(b);
        }
    }

    /// Words with their formatting codes, `B<…>` and the rest, nested.
    fn codes(&mut self, text: &str, b: &mut Builder) {
        let mut plain = String::new();
        let mut i = 0;
        while i < text.len() {
            let rest = &text[i..];
            if let Some((letter, inner, n)) = code_at(rest) {
                if !plain.is_empty() {
                    b.folded(&std::mem::take(&mut plain));
                }
                self.code(letter, inner, b);
                i += n;
                continue;
            }
            let c = rest.chars().next().expect("not at the end");
            plain.push(c);
            i += c.len_utf8();
        }
        if !plain.is_empty() {
            b.folded(&plain);
        }
    }

    fn code(&mut self, letter: char, inner: &str, b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            b.folded(inner);
            return;
        }
        self.depth += 1;
        match letter {
            'B' => {
                b.look.bold += 1;
                self.codes(inner, b);
                b.look.bold -= 1;
            }
            'I' | 'F' => {
                b.look.italic += 1;
                self.codes(inner, b);
                b.look.italic -= 1;
            }
            'C' => {
                b.look.code += 1;
                self.codes(inner, b);
                b.look.code -= 1;
            }
            'L' => {
                // `text|target`, `name/"section"`, a URL.
                let shown = match inner.split_once('|') {
                    Some((text, _)) => text.to_owned(),
                    None => inner.replace('"', ""),
                };
                b.look.link += 1;
                self.codes(&shown, b);
                b.look.link -= 1;
            }
            'S' => {
                let kept = inner.replace(' ', "\u{a0}");
                self.codes(&kept, b);
            }
            'E' => b.folded(&entity(inner)),
            // An index entry and a zero-width break show nothing.
            _ => {}
        }
        self.depth -= 1;
    }
}

/// A formatting code at the start of `text`: its letter, what is inside
/// it, and its length.
fn code_at(text: &str) -> Option<(char, &str, usize)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(|c| "BICFLESXZ".contains(*c))?;
    let after = &text[1..];
    let n = after.chars().take_while(|c| *c == '<').count();
    if n == 0 {
        return None;
    }
    if n == 1 {
        // `>` closes; a code inside opens a level of its own.
        let mut depth = 1;
        let bytes = after.as_bytes();
        let mut k = 1;
        while k < bytes.len() {
            match bytes[k] {
                b'<' if k > 0 && bytes[k - 1].is_ascii_uppercase() => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((letter, &after[1..k], k + 2));
                    }
                }
                _ => {}
            }
            k += 1;
        }
        return None;
    }
    // `<< … >>`: white space after the opening, and before the closing.
    let open = &after[n..];
    if !open.starts_with(char::is_whitespace) {
        return None;
    }
    let close = format!(" {}", ">".repeat(n));
    let end = open.find(&close)?;
    Some((letter, open[..end].trim(), 1 + n + end + close.len()))
}

/// `E<…>`: a name, or a number in decimal, `0x` hex or `0` octal.
fn entity(name: &str) -> String {
    let code = if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if name.starts_with('0') && name.len() > 1 {
        u32::from_str_radix(&name[1..], 8).ok()
    } else {
        name.parse().ok()
    };
    if let Some(c) = code.and_then(char::from_u32) {
        return c.to_string();
    }
    match name {
        "lt" => "<".into(),
        "gt" => ">".into(),
        "verbar" => "|".into(),
        "sol" => "/".into(),
        _ => crate::html::decode(&format!("&{name};")).into_owned(),
    }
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

    #[test]
    fn headings_lists_codes_and_verbatim() {
        let pod = "kod öncesi\n\n=head1 AD\n\nBir B<kalın> I<< eğik> yazı >> C<kod B<iç>> L<bağ|https://x> \
                   E<lt>E<gt>E<0x41> Z<>X<dizin>son.\n\n=cut\n\ngizli kod\n\n=pod\n\n=over 4\n\n=item *\n\nmadde\n\n=back\n\n\
                   =over\n\n=item Terim\n\nTanım.\n\n=back\n\n    kod bir\n\n  kod iki\n\nSon.\n";
        let flow = flow(pod.as_bytes()).unwrap();
        let p = paras(&flow);
        let all: Vec<String> = p.iter().map(|p| p.text()).collect();
        assert_eq!((p[0].heading, all[0].as_str()), (1, "AD"));
        assert_eq!(all[1], "Bir kalın eğik> yazı kod iç bağ <>A son.");
        assert!(p[1].runs.iter().any(|r| r.bold && r.text == "kalın"));
        assert!(p[1].runs.iter().any(|r| r.italic && r.text == "eğik> yazı"));
        assert!(p[1].runs.iter().any(|r| r.code && r.bold && r.text == "iç"));
        assert!(p[1].runs.iter().any(|r| r.underline && r.text == "bağ"));
        assert!(
            !all.iter()
                .any(|t| t.contains("gizli") || t.contains("öncesi"))
        );
        assert_eq!((p[2].mark.as_str(), all[2].as_str()), ("•", "madde"));
        assert!(p[3].runs[0].bold && all[3] == "Terim");
        assert_eq!(all[4], "Tanım.");
        assert!(p[5].runs[0].code);
        assert_eq!(all[5], "  kod bir\n\nkod iki");
        assert_eq!(all[6], "Son.");
    }
}
