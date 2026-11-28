//! LaTeX as a flow, and BibTeX as its list of references. LaTeX is not
//! typeset: the title the preamble gives, sections, paragraphs, the marks
//! and font switches on words (scoped to their groups), quotes and
//! theorems, verbatim and listings, lists, `tabular` (with `\multicolumn`),
//! math as written, figures by their files and captions, footnotes at the
//! end, and the document's own `\newcommand`s, expanded a bounded number of
//! times. A command it does not know shows its last argument. pandoc's
//! `latex-reader.latex` is the reference.

use std::collections::HashMap;

use scour_flow::Flow;

use crate::build::Builder;
use crate::inline::{MOST_DEPTH, MOST_EXPANSIONS};

thread_local! {
    /// Bytes brace matching may still read: a `{` that never closes is read
    /// to the end from every brace before it, and this keeps that linear.
    static SCAN: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// The document in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    SCAN.set(text.len().saturating_mul(16).max(1 << 20));
    let mut t = Tex::default();
    let body = match text.find("\\begin{document}") {
        Some(at) => {
            t.preamble(&text[..at]);
            let rest = &text[at + "\\begin{document}".len()..];
            rest.find("\\end{document}")
                .map_or(rest, |end| &rest[..end])
        }
        None => text.as_str(),
    };
    t.chapters = body.contains("\\chapter");
    let mut b = Builder::default();
    t.run(body, &mut b);
    t.footnotes(&mut b);
    Ok(b.finish())
}

#[derive(Default)]
struct Tex {
    title: String,
    author: String,
    date: String,
    /// `\newcommand{\name}[n]{body}`: its arguments' count and body.
    macros: HashMap<String, (usize, String)>,
    notes: Vec<String>,
    chapters: bool,
    depth: usize,
    expansions: usize,
}

/// What is between the braces `text` starts with, and the length taken;
/// `\{` and `\}` are not braces.
fn group(text: &str) -> Option<(&str, usize)> {
    delimited(text, b'{', b'}')
}

fn delimited(text: &str, open: u8, close: u8) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    if b.first() != Some(&open) || SCAN.get() == 0 {
        return None;
    }
    let found = delimited_here(text, open, close);
    SCAN.set(SCAN.get().saturating_sub(found.map_or(b.len(), |(_, n)| n)));
    found
}

fn delimited_here(text: &str, open: u8, close: u8) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'%' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Past white space (and comments) to the next thing.
fn skip_space(text: &str) -> usize {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' | b'\n' => i += 1,
            b'%' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    i
}

/// A command's arguments: an optional `[…]` and `n` groups, and the length
/// taken. A group may be a single character, as TeX allows.
fn args(text: &str, n: usize) -> (Option<&str>, Vec<&str>, usize) {
    let mut i = 0;
    let mut optional = None;
    let s = skip_space(text);
    if text[s..].starts_with('[')
        && let Some((inner, len)) = delimited(&text[s..], b'[', b']')
    {
        optional = Some(inner);
        i = s + len;
    }
    let mut out = Vec::new();
    for _ in 0..n {
        let s = i + skip_space(&text[i..]);
        // A blank line ends what arguments may be.
        if text[i..s].contains("\n\n") {
            break;
        }
        if let Some((inner, len)) = group(&text[s..]) {
            out.push(inner);
            i = s + len;
        } else if let Some(c) = text[s..].chars().next().filter(|c| !"\\}%".contains(*c)) {
            out.push(&text[s..s + c.len_utf8()]);
            i = s + c.len_utf8();
        } else {
            break;
        }
    }
    (optional, out, i)
}

/// An accent over `base`: `\'e` is é.
fn accent(mark: char, base: &str) -> String {
    let composed = match (mark, base) {
        ('\'', "e") => "é",
        ('\'', "a") => "á",
        ('\'', "i" | "\\i") => "í",
        ('\'', "o") => "ó",
        ('\'', "u") => "ú",
        ('\'', "E") => "É",
        ('`', "e") => "è",
        ('`', "a") => "à",
        ('^', "e") => "ê",
        ('^', "a") => "â",
        ('^', "o") => "ô",
        ('^', "i" | "\\i") => "î",
        ('"', "o") => "ö",
        ('"', "u") => "ü",
        ('"', "a") => "ä",
        ('"', "O") => "Ö",
        ('"', "U") => "Ü",
        ('"', "A") => "Ä",
        ('~', "n") => "ñ",
        ('c', "c") => "ç",
        ('c', "C") => "Ç",
        ('c', "s") => "ş",
        ('c', "S") => "Ş",
        ('u', "g") => "ğ",
        ('u', "G") => "Ğ",
        ('v', "s") => "š",
        ('v', "c") => "č",
        ('v', "z") => "ž",
        ('H', "o") => "ő",
        ('.', "I") => "İ",
        _ => "",
    };
    if !composed.is_empty() {
        return composed.to_owned();
    }
    let combining = match mark {
        '\'' => '\u{301}',
        '`' => '\u{300}',
        '^' => '\u{302}',
        '"' => '\u{308}',
        '~' => '\u{303}',
        'c' => '\u{327}',
        '=' => '\u{304}',
        'u' => '\u{306}',
        'v' => '\u{30c}',
        'H' => '\u{30b}',
        '.' => '\u{307}',
        'k' => '\u{328}',
        'r' => '\u{30a}',
        'd' => '\u{323}',
        'b' => '\u{331}',
        _ => return base.to_owned(),
    };
    format!("{}{combining}", base.trim_start_matches('\\'))
}

/// A command that is a character, or nothing.
fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "ldots" | "dots" | "textellipsis" => "…",
        "textbackslash" | "backslash" => "\\",
        "textgreater" => ">",
        "textless" => "<",
        "textbar" => "|",
        "textasciitilde" | "sim" => "~",
        "textasciicircum" => "^",
        "textunderscore" => "_",
        "textendash" => "–",
        "textemdash" => "—",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        "textbullet" => "•",
        "textdegree" => "°",
        "textregistered" => "®",
        "texttrademark" => "™",
        "copyright" | "textcopyright" => "©",
        "S" | "textsection" => "§",
        "P" | "textparagraph" => "¶",
        "dag" | "textdagger" => "†",
        "ddag" | "textdaggerdbl" => "‡",
        "euro" | "texteuro" => "€",
        "pounds" | "textsterling" => "£",
        "LaTeX" => "LaTeX",
        "TeX" => "TeX",
        "LaTeXe" => "LaTeX2ε",
        "i" => "ı",
        "j" => "ȷ",
        "ss" => "ß",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "o" => "ø",
        "O" => "Ø",
        "aa" => "å",
        "AA" => "Å",
        "l" => "ł",
        "L" => "Ł",
        "guillemotleft" | "guillemetleft" => "«",
        "guillemotright" | "guillemetright" => "»",
        "quad" | "qquad" | "enspace" | "thinspace" | "space" | "nobreakspace" => " ",
        "textvisiblespace" => "␣",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "lambda" => "λ",
        "mu" => "μ",
        "pi" => "π",
        "sigma" => "σ",
        "omega" => "ω",
        "infty" => "∞",
        "times" => "×",
        "cdot" => "·",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "rightarrow" | "to" => "→",
        "leftarrow" => "←",
        "Rightarrow" => "⇒",
        "pm" => "±",
        "in" => "∈",
        "wedge" => "∧",
        "vee" => "∨",
        "today" | "noindent" | "indent" | "centering" | "raggedright" | "raggedleft"
        | "clearpage" | "cleardoublepage" | "newpage" | "pagebreak" | "nopagebreak"
        | "linebreak" | "nolinebreak" | "smallskip" | "medskip" | "bigskip" | "vfill" | "hfill"
        | "protect" | "relax" | "tableofcontents" | "listoffigures" | "listoftables"
        | "appendix" | "frontmatter" | "mainmatter" | "backmatter" | "normalsize" | "small"
        | "footnotesize" | "scriptsize" | "tiny" | "large" | "Large" | "LARGE" | "huge"
        | "Huge" | "hline" | "toprule" | "midrule" | "bottomrule" | "printbibliography" | "par"
        | "selectlanguage" | "onehalfspacing" | "doublespacing" | "singlespacing" | "sloppy"
        | "fussy" | "allowbreak" | "displaystyle" | "textstyle" | "left" | "right" | "big"
        | "Big" | "bigg" | "Bigg" | "nonumber" | "notag" | "VerbatimFootnotes" | "item" | "and" => {
            ""
        }
        _ => return None,
    })
}

/// Commands that switch the font until their group closes.
fn switch(name: &str) -> Option<&'static str> {
    Some(match name {
        "bf" | "bfseries" => "bold",
        "it" | "itshape" | "em" | "sl" | "slshape" => "italic",
        "tt" | "ttfamily" => "code",
        "rm" | "rmfamily" | "normalfont" | "upshape" | "mdseries" | "sffamily" | "sf" | "sc"
        | "scshape" => "plain",
        _ => return None,
    })
}

/// Commands whose arguments say nothing on the page, and how many they take.
fn silent(name: &str) -> Option<usize> {
    Some(match name {
        "label"
        | "index"
        | "hspace"
        | "vspace"
        | "pagestyle"
        | "thispagestyle"
        | "setlength"
        | "addtolength"
        | "setcounter"
        | "addtocounter"
        | "pagenumbering"
        | "bibliographystyle"
        | "bibliography"
        | "addbibresource"
        | "usepackage"
        | "documentclass"
        | "nocite"
        | "phantom"
        | "hphantom"
        | "vphantom"
        | "linespread"
        | "fontsize"
        | "graphicspath"
        | "hypersetup"
        | "geometry"
        | "newpage"
        | "enlargethispage"
        | "addcontentsline"
        | "markboth"
        | "markright"
        | "color"
        | "definecolor"
        | "newcounter"
        | "newlength"
        | "theoremstyle"
        | "lstset"
        | "captionsetup"
        | "renewenvironment"
        | "newenvironment"
        | "DeclareMathOperator"
        | "newtheorem"
        | "include"
        | "input"
        | "includeonly"
        | "vskip"
        | "hskip"
        | "kern"
        | "raisebox"
        | "setmainfont"
        | "setsansfont"
        | "setmonofont" => match name {
            "setlength" | "addtolength" | "setcounter" | "addtocounter" | "markboth"
            | "definecolor" | "newtheorem" | "raisebox" => 2,
            "newenvironment" | "renewenvironment" => 3,
            "DeclareMathOperator" => 2,
            _ => 1,
        },
        _ => return None,
    })
}

impl Tex {
    fn preamble(&mut self, text: &str) {
        let mut i = 0;
        while let Some(at) = text[i..].find('\\') {
            let at = i + at;
            let rest = &text[at + 1..];
            let name_len = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let name = &rest[..name_len];
            let after = &rest[name_len..];
            match name {
                "title" | "author" | "date" => {
                    let (_, a, n) = args(after, 1);
                    if let Some(v) = a.first() {
                        let v = (*v).to_owned();
                        match name {
                            "title" => self.title = v,
                            "author" => self.author = v,
                            _ => self.date = v,
                        }
                    }
                    i = at + 1 + name_len + n;
                }
                "newcommand" | "renewcommand" | "providecommand" | "def" => {
                    i = at + 1 + name_len + self.define(name, after);
                }
                _ => i = at + 1 + name_len.max(1),
            }
            if i >= text.len() {
                break;
            }
        }
    }

    /// `\newcommand{\x}[n]{body}` or `\def\x{body}`, kept; its length.
    fn define(&mut self, how: &str, after: &str) -> usize {
        let s = skip_space(after);
        let (name, mut i) = if let Some((inner, n)) = group(&after[s..]) {
            (inner.trim().trim_start_matches('\\').to_owned(), s + n)
        } else if let Some(r) = after[s..].strip_prefix('\\') {
            let n = r
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(r.len())
                .max(1);
            (r[..n].to_owned(), s + 1 + n)
        } else {
            return s;
        };
        let mut count = 0;
        if how == "def" {
            // `#1#2` before the body.
            while after[i..].starts_with('#') && after.len() > i + 1 {
                count += 1;
                i += 2;
            }
        } else {
            let s = i + skip_space(&after[i..]);
            if let Some((n, len)) = delimited(&after[s..], b'[', b']') {
                count = n.trim().parse().unwrap_or(0);
                i = s + len;
                // A default for the first, `[default]`: passed over.
                let s = i + skip_space(&after[i..]);
                if let Some((_, len)) = delimited(&after[s..], b'[', b']') {
                    i = s + len;
                }
            }
        }
        let s = i + skip_space(&after[i..]);
        if let Some((body, len)) = group(&after[s..]) {
            self.macros.insert(name, (count.min(9), body.to_owned()));
            return s + len;
        }
        i
    }

    fn heading(&mut self, b: &mut Builder, level: u8, words: &str) {
        b.heading(level.clamp(1, 6));
        self.run(words, b);
        b.end_heading();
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
            self.run(note, b);
            b.flush();
        }
        b.look.quiet -= 1;
    }

    fn with_look(&mut self, b: &mut Builder, look: &str, text: &str) {
        let n = match look {
            "bold" => &mut b.look.bold,
            "italic" => &mut b.look.italic,
            "code" => &mut b.look.code,
            "underline" => &mut b.look.underline,
            "strike" => &mut b.look.strike,
            "link" => &mut b.look.link,
            "quiet" => &mut b.look.quiet,
            _ => {
                self.run(text, b);
                return;
            }
        };
        *n = n.saturating_add(1);
        self.run(text, b);
        let n = match look {
            "bold" => &mut b.look.bold,
            "italic" => &mut b.look.italic,
            "code" => &mut b.look.code,
            "underline" => &mut b.look.underline,
            "strike" => &mut b.look.strike,
            "link" => &mut b.look.link,
            _ => &mut b.look.quiet,
        };
        *n = n.saturating_sub(1);
    }

    /// Words and blocks: everything in `text`, read once.
    fn run(&mut self, text: &str, b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            b.folded(text);
            return;
        }
        self.depth += 1;
        // The font switches this group made, undone at its end.
        let mut switched: Vec<&'static str> = Vec::new();
        let mut plain = String::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < text.len() && !b.full() {
            let c = text[i..].chars().next().expect("not at the end");
            match c {
                '%' => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    // The line's end after a comment is not a space.
                    i += 1;
                    let n = skip_space(&text[i.min(text.len())..]);
                    if !text[i.min(text.len())..i.min(text.len()) + n].contains('\n') {
                        i += n;
                    }
                }
                '\n' => {
                    // A blank line ends the paragraph.
                    let n = skip_space(&text[i..]);
                    if text[i + 1..i + n].contains('\n') {
                        self.flush_plain(b, &mut plain);
                        b.flush();
                    } else {
                        plain.push(' ');
                    }
                    i += n;
                }
                '{' => match group(&text[i..]) {
                    Some((inner, n)) => {
                        self.flush_plain(b, &mut plain);
                        self.run(inner, b);
                        i += n;
                    }
                    None => i += 1,
                },
                '}' => i += 1,
                '~' => {
                    plain.push('\u{a0}');
                    i += 1;
                }
                '$' => {
                    let display = text[i..].starts_with("$$");
                    let open = if display { 2 } else { 1 };
                    let close = if display { "$$" } else { "$" };
                    let body = &text[i + open..];
                    let end = find_unescaped(body, close).unwrap_or(body.len());
                    self.flush_plain(b, &mut plain);
                    self.math(b, &body[..end], display);
                    i += open + end + close.len();
                }
                '-' if text[i..].starts_with("---") => {
                    plain.push('—');
                    i += 3;
                }
                '-' if text[i..].starts_with("--") => {
                    plain.push('–');
                    i += 2;
                }
                '`' if text[i..].starts_with("``") => {
                    plain.push('“');
                    i += 2;
                }
                '`' => {
                    plain.push('‘');
                    i += 1;
                }
                '\'' if text[i..].starts_with("''") => {
                    plain.push('”');
                    i += 2;
                }
                '\'' => {
                    plain.push('’');
                    i += 1;
                }
                '&' => {
                    plain.push(' ');
                    i += 1;
                }
                '\\' => {
                    let n = self.command(&text[i + 1..], b, &mut plain, &mut switched);
                    i += 1 + n;
                }
                _ => {
                    plain.push(c);
                    i += c.len_utf8();
                }
            }
        }
        self.flush_plain(b, &mut plain);
        for look in switched {
            match look {
                "bold" => b.look.bold = b.look.bold.saturating_sub(1),
                "italic" => b.look.italic = b.look.italic.saturating_sub(1),
                "code" => b.look.code = b.look.code.saturating_sub(1),
                _ => {}
            }
        }
        self.depth -= 1;
    }

    fn flush_plain(&mut self, b: &mut Builder, plain: &mut String) {
        if !plain.is_empty() {
            b.folded(plain);
            plain.clear();
        }
    }

    fn math(&mut self, b: &mut Builder, math: &str, display: bool) {
        let shown = math.split_whitespace().collect::<Vec<_>>().join(" ");
        if display {
            b.code_block(math.trim());
        } else {
            b.look.italic += 1;
            b.folded(&shown);
            b.look.italic -= 1;
        }
    }

    /// The command after a `\` at `text`'s start, and its length.
    fn command(
        &mut self,
        text: &str,
        b: &mut Builder,
        plain: &mut String,
        switched: &mut Vec<&'static str>,
    ) -> usize {
        let Some(first) = text.chars().next() else {
            return 0;
        };
        if !first.is_ascii_alphabetic() {
            let n = first.len_utf8();
            match first {
                '\\' => {
                    self.flush_plain(b, plain);
                    b.words("\n", false);
                    // `\\[2pt]`
                    let rest = &text[n..];
                    if let Some((_, len)) = delimited(rest, b'[', b']') {
                        return n + len;
                    }
                }
                '&' | '%' | '$' | '#' | '_' | '{' | '}' => plain.push(first),
                ' ' | ',' | ';' | ':' | '>' => plain.push(' '),
                '!' | '-' | '/' | '@' => {}
                '\'' | '`' | '^' | '"' | '~' | '=' | '.' => {
                    let rest = &text[n..];
                    let (base, len) = match group(rest) {
                        Some((inner, len)) => (inner.to_owned(), len),
                        None => match rest.chars().next() {
                            Some('\\') => {
                                let m = rest[1..]
                                    .find(|c: char| !c.is_ascii_alphabetic())
                                    .unwrap_or(rest.len() - 1);
                                (rest[..1 + m].to_owned(), 1 + m)
                            }
                            Some(c) => (c.to_string(), c.len_utf8()),
                            None => (String::new(), 0),
                        },
                    };
                    plain.push_str(&accent(first, &base));
                    return n + len;
                }
                '(' | '[' => {
                    // `\( … \)` and `\[ … \]`.
                    let close = if first == '(' { "\\)" } else { "\\]" };
                    let body = &text[n..];
                    let end = body.find(close).unwrap_or(body.len());
                    self.flush_plain(b, plain);
                    self.math(b, &body[..end], first == '[');
                    return n + end + close.len();
                }
                _ => {}
            }
            return n;
        }
        let name_len = text
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(text.len());
        let name = &text[..name_len];
        let mut i = name_len;
        // `\section*`
        let starred = text[i..].starts_with('*');
        if starred {
            i += 1;
        }
        let after = &text[i..];
        // An accent written with a letter: `\c{c}`, `\u{g}`, `\v s`.
        if name_len == 1 && "cuvHkrdb".contains(name) && !after.starts_with(char::is_alphabetic) {
            let (_, a, n) = args(after, 1);
            if let Some(base) = a.first() {
                plain.push_str(&accent(name.chars().next().unwrap_or(' '), base));
                return i + n;
            }
        }
        if let Some(s) = symbol(name) {
            plain.push_str(s);
            // A command's name ends at the space after it, which is not a space.
            return i + if after.starts_with("{}") { 2 } else { 0 };
        }
        if let Some(look) = switch(name) {
            self.flush_plain(b, plain);
            match look {
                "bold" => b.look.bold += 1,
                "italic" => b.look.italic += 1,
                "code" => b.look.code += 1,
                _ => {}
            }
            switched.push(look);
            return i + skip_space(after).min(1);
        }
        if let Some(n) = silent(name) {
            let (_, _, len) = args(after, n);
            return i + len;
        }
        self.flush_plain(b, plain);
        let level = |depth: u8| depth + u8::from(self.chapters);
        match name {
            "part" => return i + self.sectioning(b, after, 1),
            "chapter" => {
                return i + self.sectioning(b, after, 1 + u8::from(!self.title.is_empty()));
            }
            "section" => return i + self.sectioning(b, after, level(2)),
            "subsection" => return i + self.sectioning(b, after, level(3)),
            "subsubsection" => return i + self.sectioning(b, after, level(4)),
            "paragraph" => return i + self.sectioning(b, after, level(5)),
            "subparagraph" => return i + self.sectioning(b, after, 6),
            "maketitle" => {
                if !self.title.is_empty() {
                    let title = self.title.clone();
                    self.heading(b, 1, &title);
                }
                for said in [self.author.clone(), self.date.clone()] {
                    if !said.is_empty() {
                        b.flush();
                        b.look.quiet += 1;
                        self.run(&said.replace("\\and", " ·"), b);
                        b.look.quiet -= 1;
                        b.flush();
                    }
                }
                return i;
            }
            "begin" => return i + self.environment(after, b),
            "end" => return i + args(after, 1).2,
            "item" => return i,
            "verb" | "lstinline" => {
                // `\verb!x!`: the next character delimits it.
                let Some(delim) = after.chars().next() else {
                    return i;
                };
                if delim == '{' {
                    let (_, a, n) = args(after, 1);
                    b.words(a.first().copied().unwrap_or(""), true);
                    return i + n;
                }
                let body = &after[delim.len_utf8()..];
                let end = body.find(delim).unwrap_or(body.len());
                b.words(&body[..end], true);
                return i + delim.len_utf8() + end + delim.len_utf8().min(body.len() - end);
            }
            "newcommand" | "renewcommand" | "providecommand" | "def" => {
                return i + self.define(name, after);
            }
            "title" | "author" | "date" => {
                let (_, a, n) = args(after, 1);
                let v = a.first().map(|s| (*s).to_owned()).unwrap_or_default();
                match name {
                    "title" => self.title = v,
                    "author" => self.author = v,
                    _ => self.date = v,
                }
                return i + n;
            }
            _ => {}
        }
        // A command of the document's own.
        if self.expansions < MOST_EXPANSIONS
            && let Some((count, body)) = self.macros.get(name).cloned()
        {
            self.expansions += 1;
            let (_, a, n) = args(after, count);
            let mut expanded = body;
            for (k, arg) in a.iter().enumerate().rev() {
                expanded = expanded.replace(&format!("#{}", k + 1), arg);
            }
            self.run(&expanded, b);
            return i + n;
        }
        let one = |s: &Self| -> (Vec<String>, usize) {
            let _ = s;
            let (_, a, n) = args(after, 1);
            (a.iter().map(|x| (*x).to_owned()).collect(), n)
        };
        match name {
            "emph" | "textit" | "textsl" | "mathit" => {
                let (a, n) = one(self);
                self.with_look(b, "italic", a.first().map_or("", String::as_str));
                i + n
            }
            "textbf" | "mathbf" | "boldsymbol" => {
                let (a, n) = one(self);
                self.with_look(b, "bold", a.first().map_or("", String::as_str));
                i + n
            }
            "texttt" | "mathtt" | "code" | "path" | "file" | "cmd" => {
                let (a, n) = one(self);
                self.with_look(b, "code", a.first().map_or("", String::as_str));
                i + n
            }
            "underline" | "uline" | "uuline" => {
                let (a, n) = one(self);
                self.with_look(b, "underline", a.first().map_or("", String::as_str));
                i + n
            }
            "sout" | "st" | "xout" | "cancel" => {
                let (a, n) = one(self);
                self.with_look(b, "strike", a.first().map_or("", String::as_str));
                i + n
            }
            "url" | "nolinkurl" => {
                let (a, n) = one(self);
                b.look.link += 1;
                b.folded(a.first().map_or("", String::as_str));
                b.look.link -= 1;
                i + n
            }
            "href" => {
                let (_, a, n) = args(after, 2);
                let words = a.get(1).or(a.first()).copied().unwrap_or("");
                self.with_look(b, "link", words);
                i + n
            }
            "hyperlink" | "hyperref" => {
                let (_, a, n) = args(after, if name == "hyperlink" { 2 } else { 1 });
                self.with_look(b, "link", a.last().copied().unwrap_or(""));
                i + n
            }
            "footnote" | "footnotetext" => {
                let (_, a, n) = args(after, 1);
                self.notes
                    .push(a.first().map(|s| (*s).to_owned()).unwrap_or_default());
                b.folded(&format!("[{}]", self.notes.len()));
                i + n
            }
            "cite" | "citep" | "citet" | "parencite" | "textcite" | "autocite" | "citeauthor"
            | "citeyear" | "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref"
            | "nameref" => {
                let (_, a, n) = args(after, 1);
                let key = a.first().copied().unwrap_or("");
                b.folded(&format!("[{key}]"));
                i + n
            }
            "includegraphics" => {
                let (_, a, n) = args(after, 1);
                b.flush();
                b.look.quiet += 1;
                b.folded(&format!("🖼 {}", a.first().copied().unwrap_or("")));
                b.look.quiet -= 1;
                b.flush();
                i + n
            }
            "caption" => {
                let (_, a, n) = args(after, 1);
                b.flush();
                b.look.quiet += 1;
                self.run(a.first().copied().unwrap_or(""), b);
                b.look.quiet -= 1;
                b.flush();
                i + n
            }
            "rule" | "hrule" | "hrulefill" => {
                let (_, _, n) = args(after, if name == "rule" { 2 } else { 0 });
                b.rule();
                i + n
            }
            "textsuperscript" | "textsubscript" | "textsc" | "textrm" | "textsf" | "textup"
            | "textmd" | "textnormal" | "mbox" | "hbox" | "text" | "mathrm" | "mathsf"
            | "mathcal" | "mathbb" | "operatorname" | "ensuremath" | "fbox" | "framebox"
            | "makebox" | "emph*" | "frametitle" | "framesubtitle" | "centerline" | "textls"
            | "enquote" | "foreignquote" | "uppercase" | "lowercase" | "MakeUppercase"
            | "MakeLowercase" => {
                let (_, a, n) = args(after, 1);
                let words = a.first().copied().unwrap_or("");
                match name {
                    "enquote" => {
                        b.folded("“");
                        self.run(words, b);
                        b.folded("”");
                    }
                    "frametitle" => self.heading(b, 2, words),
                    _ => self.run(words, b),
                }
                i + n
            }
            "textcolor" | "colorbox" | "foreignlanguage" | "fcolorbox" => {
                let (_, a, n) = args(after, if name == "fcolorbox" { 3 } else { 2 });
                self.run(a.last().copied().unwrap_or(""), b);
                i + n
            }
            "multicolumn" | "multirow" => {
                let (_, a, n) = args(after, 3);
                self.run(a.last().copied().unwrap_or(""), b);
                i + n
            }
            "bibitem" => {
                let (_, _, n) = args(after, 1);
                i + n
            }
            "newline" | "break" => {
                b.words("\n", false);
                i
            }
            // A command this does not know: its last argument, if it has
            // one, is what it shows.
            _ => {
                let mut n = 0;
                let mut last = None;
                loop {
                    let s = n + skip_space(&after[n..]);
                    if after[n..s].contains('\n') {
                        break;
                    }
                    match group(&after[s..]) {
                        Some((inner, len)) => {
                            last = Some(inner);
                            n = s + len;
                        }
                        None => break,
                    }
                }
                if let Some(last) = last {
                    self.run(last, b);
                    i + n
                } else {
                    i + skip_space(after).min(usize::from(after.starts_with(' ')))
                }
            }
        }
    }

    fn sectioning(&mut self, b: &mut Builder, after: &str, level: u8) -> usize {
        let (_, a, n) = args(after, 1);
        let words = a.first().copied().unwrap_or("").to_owned();
        self.heading(b, level, &words);
        n
    }

    /// `\begin{name}…\end{name}` after its `\begin`, and its length.
    fn environment(&mut self, after: &str, b: &mut Builder) -> usize {
        let (_, a, n) = args(after, 1);
        let Some(name) = a.first().map(|s| s.trim().to_owned()) else {
            return n;
        };
        let rest = &after[n..];
        let base = name.trim_end_matches('*');
        let verbatim = matches!(
            base,
            "verbatim"
                | "Verbatim"
                | "lstlisting"
                | "minted"
                | "alltt"
                | "comment"
                | "BVerbatim"
                | "LVerbatim"
                | "spverbatim"
                | "filecontents"
        );
        let close = format!("\\end{{{name}}}");
        let end = if verbatim {
            rest.find(&close)
        } else {
            matching_end(rest, &name)
        }
        .unwrap_or(rest.len());
        let inner = &rest[..end];
        let taken = n + (end + close.len()).min(rest.len());
        b.flush();
        match base {
            "verbatim" | "Verbatim" | "lstlisting" | "alltt" | "BVerbatim" | "LVerbatim"
            | "spverbatim" | "minted" => {
                let mut code = inner;
                // Options and a language before the lines: `[…]{rust}`.
                if code.starts_with('[')
                    && let Some((_, len)) = delimited(code, b'[', b']')
                {
                    code = &code[len..];
                }
                if base == "minted"
                    && let Some((lang, len)) = group(code)
                {
                    b.caption(lang);
                    code = &code[len..];
                }
                b.code_block(
                    code.trim_start_matches(' ')
                        .trim_start_matches('\n')
                        .trim_end(),
                );
            }
            "comment" | "filecontents" | "tikzpicture" | "pgfpicture" | "picture"
            | "thebibliography"
                if base != "thebibliography" =>
            {
                if base != "comment" && base != "filecontents" {
                    b.look.quiet += 1;
                    b.folded("🖼 (drawing)");
                    b.look.quiet -= 1;
                    b.flush();
                }
            }
            "quote" | "quotation" | "verse" | "displayquote" | "abstract" => {
                b.quote();
                if base == "abstract" {
                    b.caption("Abstract");
                }
                self.run(inner, b);
                b.end_quote();
            }
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
            | "inparaenum" | "thebibliography" | "list" | "enumerate*" | "itemize*" => {
                self.list(base, inner, b);
            }
            "tabular" | "tabular*" | "tabularx" | "longtable" | "tabu" | "array" | "tabulary"
            | "supertabular" => self.tabular(base, inner, b),
            "equation" | "align" | "gather" | "multline" | "eqnarray" | "displaymath" | "math"
            | "flalign" | "alignat" | "split" => {
                b.code_block(inner.trim());
            }
            "theorem" | "lemma" | "proof" | "definition" | "corollary" | "proposition"
            | "example" | "remark" | "note" | "conjecture" | "claim" | "exercise" | "problem"
            | "solution" | "observation" | "fact" => {
                let mut said = base.to_owned();
                if let Some(c) = said.get_mut(..1) {
                    c.make_ascii_uppercase();
                }
                b.quote();
                let (title, body) = match delimited(inner.trim_start(), b'[', b']') {
                    Some((t, len)) => (format!("{said} ({t})"), &inner.trim_start()[len..]),
                    None => (said, inner),
                };
                b.caption(&title);
                self.run(body, b);
                b.end_quote();
            }
            "obeylines" => {
                for line in inner.lines().filter(|l| !l.trim().is_empty()) {
                    self.run(line, b);
                    b.words("\n", false);
                }
                b.flush();
            }
            // Figures, tables, centring, minipages and the rest: what is
            // inside them.
            _ => {
                let mut body = inner;
                // Placement and widths: `[htbp]`, `{0.5\textwidth}`.
                if body.starts_with('[')
                    && let Some((_, len)) = delimited(body, b'[', b']')
                {
                    body = &body[len..];
                }
                if matches!(
                    base,
                    "minipage" | "wrapfigure" | "multicols" | "columns" | "column"
                ) && let Some((_, len)) = group(body.trim_start())
                {
                    body = &body.trim_start()[len..];
                }
                self.run(body, b);
            }
        }
        b.flush();
        taken
    }

    fn list(&mut self, kind: &str, inner: &str, b: &mut Builder) {
        let numbered = matches!(
            kind,
            "enumerate" | "compactenum" | "inparaenum" | "thebibliography" | "enumerate*"
        );
        let mut body = inner;
        // `[1.]` or `{99}` after the opening.
        if body.trim_start().starts_with('[')
            && let Some((_, len)) = delimited(body.trim_start(), b'[', b']')
        {
            body = &body.trim_start()[len..];
        }
        if kind == "thebibliography"
            && let Some((_, len)) = group(body.trim_start())
        {
            body = &body.trim_start()[len..];
        }
        let items = split_items(body);
        if kind == "description" {
            b.quote();
        } else {
            b.list(numbered.then_some(1));
        }
        for (label, words) in items {
            if b.full() {
                break;
            }
            if kind == "description" {
                b.end_quote();
                b.flush();
                b.look.bold += 1;
                self.run(label.unwrap_or(""), b);
                b.look.bold -= 1;
                b.flush();
                b.quote();
                self.run(words, b);
                b.flush();
                continue;
            }
            b.item();
            if let Some(label) = label {
                b.mark(label.trim());
            }
            self.run(words, b);
            b.flush();
        }
        if kind == "description" {
            b.end_quote();
        } else {
            b.end_list();
        }
    }

    fn tabular(&mut self, kind: &str, inner: &str, b: &mut Builder) {
        // The column spec, and a width before it for tabularx.
        let mut body = inner;
        let take = |body: &mut &str| {
            let t = body.trim_start();
            if let Some((_, len)) = group(t) {
                *body = &t[len..];
            }
        };
        if body.trim_start().starts_with('[')
            && let Some((_, len)) = delimited(body.trim_start(), b'[', b']')
        {
            body = &body.trim_start()[len..];
        }
        if matches!(kind, "tabular*" | "tabularx" | "tabulary") {
            take(&mut body);
        }
        take(&mut body);
        if !b.table(Vec::new()) {
            self.run(body, b);
            return;
        }
        let rows = split_top(body, "\\\\");
        let mut first = true;
        for row in rows {
            let row = strip_rules(&row);
            if row.trim().is_empty() {
                continue;
            }
            // The first row is the heading when a rule is under it.
            b.row(false);
            let _ = first;
            first = false;
            for cell in split_top(&row, "&") {
                b.cell();
                let t = cell.trim();
                if let Some(rest) = t.strip_prefix("\\multicolumn") {
                    let (_, a, _) = args(rest, 3);
                    if let Some(span) = a.first().and_then(|s| s.trim().parse::<u32>().ok()) {
                        b.span(span);
                    }
                    self.run(a.get(2).copied().unwrap_or(""), b);
                } else {
                    self.run(t, b);
                }
            }
        }
        b.end_table();
    }
}

/// Where `\end{name}` closes what `\begin{name}` opened: one of the same
/// name inside closes first.
fn matching_end(text: &str, name: &str) -> Option<usize> {
    let open = format!("\\begin{{{name}}}");
    let close = format!("\\end{{{name}}}");
    let mut depth = 0;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(&open) {
            depth += 1;
            i += open.len();
        } else if rest.starts_with(&close) {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
            i += close.len();
        } else if rest.starts_with("\\\\") {
            i += 2;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// `$` that is not `\$`.
fn find_unescaped(text: &str, what: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find(what).map(|a| a + from) {
        if at == 0 || !text[..at].ends_with('\\') {
            return Some(at);
        }
        from = at + what.len();
    }
    None
}

/// `text` split at `sep` outside groups and environments.
fn split_top(text: &str, sep: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut envs = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("\\begin{") {
            envs += 1;
        } else if rest.starts_with("\\end{") {
            envs -= 1;
        }
        if depth == 0
            && envs == 0
            && rest.starts_with(sep)
            && !(sep == "&" && i > 0 && text[..i].ends_with('\\'))
        {
            out.push(text[start..i].to_owned());
            i += sep.len();
            start = i;
            continue;
        }
        match rest.as_bytes()[0] {
            b'\\' => {
                i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out.push(text[start..].to_owned());
    out
}

/// A row without its rules: `\hline`, `\toprule`, `\cline{2-3}`.
fn strip_rules(row: &str) -> String {
    let mut out = row.to_owned();
    for rule in [
        "\\hline",
        "\\toprule",
        "\\midrule",
        "\\bottomrule",
        "\\endhead",
        "\\endfirsthead",
        "\\endfoot",
        "\\endlastfoot",
    ] {
        out = out.replace(rule, "");
    }
    while let Some(at) = out.find("\\cline") {
        let rest = &out[at + 6..];
        let len =
            group(rest.trim_start()).map_or(0, |(_, l)| l + (rest.len() - rest.trim_start().len()));
        out.replace_range(at..at + 6 + len, "");
    }
    out
}

/// A list's items: each `\item` with its `[label]` and its words.
fn split_items(body: &str) -> Vec<(Option<&str>, &str)> {
    let mut starts = Vec::new();
    let mut depth = 0i32;
    let mut envs = 0i32;
    let mut i = 0;
    while i < body.len() {
        let rest = &body[i..];
        if rest.starts_with("\\begin{") {
            envs += 1;
        } else if rest.starts_with("\\end{") {
            envs -= 1;
        } else if depth == 0
            && envs == 0
            && (rest.starts_with("\\item") || rest.starts_with("\\bibitem"))
            && !rest[if rest.starts_with("\\item") { 5 } else { 8 }..]
                .starts_with(char::is_alphabetic)
        {
            starts.push(i);
        }
        match rest.as_bytes()[0] {
            b'\\' => {
                i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    let mut out = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let end = starts.get(k + 1).copied().unwrap_or(body.len());
        let item = &body[s..end];
        let after = item
            .strip_prefix("\\bibitem")
            .or_else(|| item.strip_prefix("\\item"))
            .unwrap_or(item);
        let t = after.trim_start();
        let (label, words) = match delimited(t, b'[', b']') {
            Some((label, len)) => (Some(label), &t[len..]),
            None => (None, t),
        };
        // `\bibitem{key}`: its key is not words.
        let words = if item.starts_with("\\bibitem") {
            group(words.trim_start()).map_or(words, |(_, len)| &words.trim_start()[len..])
        } else {
            words
        };
        out.push((label, words));
    }
    out
}

/// A BibTeX file as its references: each entry its authors, title, where
/// and when, its key quietly under it.
pub fn bibtex(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes);
    SCAN.set(text.len().saturating_mul(16).max(1 << 20));
    let mut strings: HashMap<String, String> = HashMap::new();
    let mut t = Tex::default();
    let mut b = Builder::default();
    let mut i = 0;
    let mut entries = 0;
    b.list(Some(1));
    while let Some(at) = text[i..].find('@') {
        let at = i + at;
        let rest = &text[at + 1..];
        let kind_len = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let kind = rest[..kind_len].to_ascii_lowercase();
        let after = rest[kind_len..].trim_start();
        let lead = rest[kind_len..].len() - after.len();
        let open = after.chars().next();
        let close = match open {
            Some('{') => b'}',
            Some('(') => b')',
            _ => {
                i = at + 1;
                continue;
            }
        };
        let Some((inner, len)) = delimited(after, open.map_or(b'{', |c| c as u8), close) else {
            break;
        };
        i = at + 1 + kind_len + lead + len;
        match kind.as_str() {
            "comment" | "preamble" => continue,
            "string" => {
                for (k, v) in fields(inner, &strings) {
                    strings.insert(k, v);
                }
                continue;
            }
            _ => {}
        }
        let (key, rest) = inner.split_once(',').unwrap_or((inner, ""));
        let f: HashMap<String, String> = fields(rest, &strings).into_iter().collect();
        let get = |k: &str| f.get(k).cloned().unwrap_or_default();
        b.item();
        let authors = {
            let a = get("author");
            if a.is_empty() { get("editor") } else { a }
        };
        let names: Vec<String> = authors
            .split(" and ")
            .map(|n| {
                // `Last, First` reads `First Last`.
                match n.split_once(',') {
                    Some((last, first)) => format!("{} {}", first.trim(), last.trim()),
                    None => n.trim().to_owned(),
                }
            })
            .filter(|n| !n.is_empty())
            .collect();
        if !names.is_empty() {
            t.run(&names.join(", "), &mut b);
            b.folded(". ");
        }
        let year = get("year");
        let title = get("title");
        if !title.is_empty() {
            b.look.italic += 1;
            t.run(&title, &mut b);
            b.look.italic -= 1;
            b.folded(". ");
        }
        let place: Vec<String> = [
            "journal",
            "booktitle",
            "publisher",
            "school",
            "institution",
            "howpublished",
        ]
        .iter()
        .map(|k| get(k))
        .filter(|v| !v.is_empty())
        .collect();
        if !place.is_empty() {
            t.run(&place.join(", "), &mut b);
            b.folded(". ");
        }
        for k in ["volume", "pages"] {
            let v = get(k);
            if !v.is_empty() {
                t.run(&format!("{k} {v}. "), &mut b);
            }
        }
        if !year.is_empty() {
            b.folded(&format!("{year}."));
        }
        b.flush();
        b.look.quiet += 1;
        b.folded(&format!("{} · {kind}", key.trim()));
        for k in ["doi", "url"] {
            let v = get(k);
            if !v.is_empty() {
                b.folded(&format!(" · {v}"));
            }
        }
        b.look.quiet -= 1;
        b.flush();
        entries += 1;
        if b.full() {
            break;
        }
    }
    b.end_list();
    if entries == 0 {
        return Err("no entries".into());
    }
    Ok(b.finish())
}

/// An entry's fields, `key = {value}`, `"value"`, a number or a string's
/// name, joined by `#`.
fn fields(text: &str, strings: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let mut j = i + eq + 1;
        let mut value = String::new();
        loop {
            j += skip_space(&text[j..]);
            let r = &text[j..];
            if let Some((inner, len)) = group(r) {
                value.push_str(inner);
                j += len;
            } else if let Some(q) = r.strip_prefix('"') {
                let end = q.find('"').unwrap_or(q.len());
                value.push_str(&q[..end]);
                j += end + 2;
            } else {
                let end = r
                    .find(|c: char| c == ',' || c == '#' || c.is_whitespace())
                    .unwrap_or(r.len());
                let word = &r[..end];
                value.push_str(
                    strings
                        .get(&word.to_ascii_lowercase())
                        .map_or(word, String::as_str),
                );
                j += end;
            }
            j += skip_space(&text[j.min(text.len())..]);
            if text[j.min(text.len())..].starts_with('#') {
                j += 1;
                continue;
            }
            break;
        }
        if !key.is_empty() {
            out.push((key, value.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
        i = j.min(text.len());
        if text[i..].starts_with(',') {
            i += 1;
        }
        if i >= text.len() || j >= text.len() {
            break;
        }
    }
    out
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
    fn a_document_in_its_commands() {
        let tex = r"\documentclass{article}
\usepackage{hyperref}
\newcommand{\ad}[1]{\textbf{#1}}
\title{Başlık}\author{Ada \and Bob}
\begin{document}
\maketitle
\section{Giriş}\label{s}
Bir \emph{eğik} \textbf{kalın} \texttt{kod} {\bf grup} sonra \href{https://x}{bağ} \ad{öz}
--- tire ``tırnak'' $x^2$ \'e\c{c}\u{g} 100\%.\footnote{Not.} % yorum
satır\\kırık

\begin{itemize}
\item bir
\item[$\star$] iki
\end{itemize}
\begin{description}\item[Terim] Tanım.\end{description}
\begin{verbatim}
fn main() {}
\end{verbatim}
\begin{tabular}{|l|r|}\hline
Ad & Sayı \\ \hline
\multicolumn{2}{c}{geniş} \\
\end{tabular}
\begin{quote}Söz.\end{quote}
\end{document}";
        let flow = flow(tex.as_bytes()).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!((p[0].heading, all[0].as_str()), (1, "Başlık"));
        assert_eq!(all[1], "Ada · Bob");
        assert_eq!((p[2].heading, all[2].as_str()), (2, "Giriş"));
        assert_eq!(
            all[3],
            "Bir eğik kalın kod grup sonra bağ öz — tire “tırnak” x^2 éçğ 100%.[1] satır\nkırık"
        );
        let runs = &p[3].runs;
        assert!(runs.iter().any(|r| r.italic && r.text == "eğik"));
        assert!(runs.iter().any(|r| r.bold && r.text == "kalın"));
        assert!(runs.iter().any(|r| r.code && r.text == "kod"));
        assert!(runs.iter().any(|r| r.bold && r.text == "grup"));
        assert!(runs.iter().any(|r| !r.bold && r.text.contains("sonra")));
        assert!(runs.iter().any(|r| r.underline && r.text == "bağ"));
        assert!(runs.iter().any(|r| r.bold && r.text == "öz"));
        assert!(!all.iter().any(|t| t.contains("yorum")));
        assert_eq!((p[4].mark.as_str(), all[4].as_str()), ("•", "bir"));
        assert_eq!(all[5], "iki");
        assert!(p[6].runs[0].bold && all[6] == "Terim");
        assert_eq!(all[7], "Tanım.");
        assert!(p[8].runs[0].code && all[8] == "fn main() {}");
        let table = flow
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(table.rows[0].cells[1].paras[0].text(), "Sayı");
        assert_eq!(table.rows[1].cells[0].span, 2);
        assert!(all.iter().any(|t| t == "Söz."));
        assert_eq!(all.last().unwrap(), "[1] Not.");
    }

    #[test]
    fn bibtex_references() {
        let bib = r#"@string{jgm = "Journal of Good Manners"}
@comment{yorum}
@article{lovelace1843,
  author = {Lovelace, Ada and Babbage, Charles},
  title = {Notes on the {Analytical} Engine},
  journal = jgm,
  year = 1843,
  doi = {10.1/x}
}"#;
        let flow = bibtex(bib.as_bytes()).unwrap();
        let all = texts(&flow);
        assert_eq!(
            all[0],
            "Ada Lovelace, Charles Babbage. Notes on the Analytical Engine. Journal of Good Manners. 1843."
        );
        assert_eq!(all[1], "lovelace1843 · article · 10.1/x");
        assert!(bibtex(b"no entries here").is_err());
    }
}
