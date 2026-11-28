//! A Texinfo manual as a flow, read as `makeinfo` lays it out for a reader:
//! the title, chapters and sections, paragraphs and their commands,
//! examples and displays, quotations, itemized, enumerated and two-column
//! tables, `@multitable`, definitions (`@deffn` and its kin) as a signature
//! over a body, the manual's own `@macro`s and `@set` values, footnotes
//! gathered at the end, and what is only for TeX, HTML or a menu passed
//! over.

use std::collections::HashMap;

use scour_flow::Flow;

use crate::build::Builder;
use crate::inline::{MOST_DEPTH, MOST_EXPANSIONS};

/// The manual in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().collect();
    let mut t = Texinfo::default();
    let mut b = Builder::default();
    t.blocks(&lines, &mut b);
    t.footnotes(&mut b);
    Ok(b.finish())
}

/// A block a line opens and `@end` closes, and what is inside it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Env {
    /// Lines as they are: code.
    Code,
    /// Lines as they are, with their commands: a display.
    Lines,
    /// Not shown: for TeX, HTML, a menu, a comment.
    Hidden,
    /// Shown as if it were not there.
    Through,
    Quote,
    Bullets,
    Numbers,
    /// `@table`: terms over their bodies, the terms in this command.
    Terms,
    Columns,
    /// `@deffn` and its kin.
    Definition,
}

fn env_of(name: &str) -> Option<Env> {
    Some(match name {
        "example" | "smallexample" | "lisp" | "smalllisp" | "verbatim" => Env::Code,
        "display" | "smalldisplay" | "format" | "smallformat" | "flushleft" | "flushright"
        | "raggedright" => Env::Lines,
        "iftex"
        | "ifhtml"
        | "ifdocbook"
        | "iflatex"
        | "ifxml"
        | "ifnotinfo"
        | "ifnotplaintext"
        | "tex"
        | "html"
        | "docbook"
        | "latex"
        | "xml"
        | "ignore"
        | "menu"
        | "detailmenu"
        | "direntry"
        | "macro"
        | "rmacro"
        | "linemacro"
        | "copying"
        | "documentdescription"
        | "titlepage"
        | "nodedescriptionblock" => Env::Hidden,
        "ifinfo"
        | "ifnottex"
        | "ifnothtml"
        | "ifplaintext"
        | "ifnotdocbook"
        | "ifnotlatex"
        | "ifnotxml"
        | "group"
        | "float"
        | "center"
        | "ifset"
        | "ifclear"
        | "ifcommanddefined"
        | "ifcommandnotdefined" => Env::Through,
        "quotation" | "smallquotation" | "cartouche" | "indentedblock" | "smallindentedblock" => {
            Env::Quote
        }
        "itemize" => Env::Bullets,
        "enumerate" => Env::Numbers,
        "table" | "ftable" | "vtable" => Env::Terms,
        "multitable" => Env::Columns,
        _ if name.starts_with("def")
            && !name.ends_with('x')
            && !name.starts_with("defindex")
            && !name.starts_with("defcodeindex")
            && name != "definfoenclose" =>
        {
            Env::Definition
        }
        _ => return None,
    })
}

#[derive(Default)]
struct Texinfo {
    values: HashMap<String, String>,
    /// A manual's macros: their parameters and body.
    macros: HashMap<String, (Vec<String>, String)>,
    notes: Vec<String>,
    title: Option<String>,
    depth: usize,
    /// Macros expanded so far.
    expansions: usize,
    done: bool,
}

/// What is between the braces `text` opens with, and the length taken:
/// `@{` and `@}` are not braces.
fn braced(text: &str) -> Option<(&str, usize)> {
    if !text.starts_with('{') {
        return None;
    }
    let mut depth = 0;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '@' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[1..i], i + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// A brace group's arguments, split at commas outside braces.
fn args(inner: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    let mut escaped = false;
    for c in inner.chars() {
        let arg = out.last_mut().expect("one at least");
        match c {
            _ if escaped => {
                escaped = false;
                arg.push(c);
            }
            '@' => {
                escaped = true;
                arg.push(c);
            }
            '{' => {
                depth += 1;
                arg.push(c);
            }
            '}' => {
                depth -= 1;
                arg.push(c);
            }
            ',' if depth == 0 => out.push(String::new()),
            _ => arg.push(c),
        }
    }
    out.into_iter().map(|a| a.trim().to_owned()).collect()
}

/// A command with no braces that stands for a character, `@dots{}` and kin.
fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "dots" => "…",
        "enddots" => "….",
        "bullet" => "•",
        "copyright" => "©",
        "registeredsymbol" => "®",
        "TeX" => "TeX",
        "LaTeX" => "LaTeX",
        "result" => "⇒",
        "expansion" => "↦",
        "print" => "⊣",
        "error" => "error→",
        "equiv" => "≡",
        "point" => "∗",
        "minus" => "−",
        "tie" => "\u{a0}",
        "comma" => ",",
        "atchar" => "@",
        "lbracechar" => "{",
        "rbracechar" => "}",
        "backslashchar" => "\\",
        "hashchar" => "#",
        "euro" => "€",
        "pounds" => "£",
        "textdegree" => "°",
        "exclamdown" => "¡",
        "questiondown" => "¿",
        "ordf" => "ª",
        "ordm" => "º",
        "geq" => "≥",
        "leq" => "≤",
        "arrow" | "click" => "→",
        "ss" => "ß",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "aa" => "å",
        "AA" => "Å",
        "o" => "ø",
        "O" => "Ø",
        "l" => "ł",
        "L" => "Ł",
        "quotedblleft" => "“",
        "quotedblright" => "”",
        "quoteleft" => "‘",
        "quoteright" => "’",
        "quotedblbase" => "„",
        "quotesinglbase" => "‚",
        "guillemetleft" | "guillemotleft" => "«",
        "guillemetright" | "guillemotright" => "»",
        "guilsinglleft" => "‹",
        "guilsinglright" => "›",
        "today" | "hrule" | "bigskip" | "medskip" | "smallskip" | "thischapter"
        | "thischaptername" | "thisfile" | "thispage" | "thistitle" => "",
        _ => return None,
    })
}

/// An accent on `base`: `@'{e}` is é.
fn accent(mark: &str, base: &str) -> String {
    let composed = match (mark, base) {
        ("'", "e") => "é",
        ("'", "a") => "á",
        ("'", "i") | ("'", "@dotless{i}") => "í",
        ("'", "o") => "ó",
        ("'", "u") => "ú",
        ("'", "E") => "É",
        ("`", "e") => "è",
        ("`", "a") => "à",
        ("^", "e") => "ê",
        ("^", "a") => "â",
        ("^", "o") => "ô",
        ("^", "i") => "î",
        ("\"", "o") => "ö",
        ("\"", "u") => "ü",
        ("\"", "a") => "ä",
        ("\"", "O") => "Ö",
        ("\"", "U") => "Ü",
        ("\"", "A") => "Ä",
        ("~", "n") => "ñ",
        (",", "c") => "ç",
        (",", "C") => "Ç",
        (",", "s") => "ş",
        (",", "S") => "Ş",
        ("u", "g") => "ğ",
        ("u", "G") => "Ğ",
        ("v", "s") => "š",
        ("v", "c") => "č",
        ("v", "z") => "ž",
        ("ringaccent", "a") => "å",
        ("dotaccent", "I") => "İ",
        ("dotless", "i") => "ı",
        ("H", "o") => "ő",
        _ => "",
    };
    if !composed.is_empty() {
        return composed.to_owned();
    }
    let combining = match mark {
        "'" => '\u{301}',
        "`" => '\u{300}',
        "^" => '\u{302}',
        "\"" => '\u{308}',
        "~" => '\u{303}',
        "," => '\u{327}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "v" => '\u{30c}',
        "H" => '\u{30b}',
        "ringaccent" => '\u{30a}',
        "dotaccent" => '\u{307}',
        "ogonek" => '\u{328}',
        "ubaraccent" => '\u{332}',
        "udotaccent" => '\u{323}',
        _ => return base.to_owned(),
    };
    format!("{base}{combining}")
}

/// A line's command, `@chapter Words`: its name and the rest.
fn line_command(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start().strip_prefix('@')?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let after = &rest[end..];
    // `@code{…}` opening a line is words, not a line's command.
    if after.starts_with('{') && !matches!(&rest[..end], "image" | "caption" | "footnote") {
        return None;
    }
    Some((&rest[..end], after.trim()))
}

impl Texinfo {
    /// Words with their commands into `b`.
    fn inline(&mut self, text: &str, b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            b.folded(text);
            return;
        }
        self.depth += 1;
        let mut plain = String::new();
        let mut i = 0;
        while i < text.len() {
            let rest = &text[i..];
            let Some(after) = rest.strip_prefix('@') else {
                let c = rest.chars().next().expect("not at the end");
                plain.push(c);
                i += c.len_utf8();
                continue;
            };
            let Some(c) = after.chars().next() else {
                break;
            };
            i += 1;
            if !c.is_ascii_alphabetic() {
                i += c.len_utf8();
                match c {
                    '@' | '{' | '}' | '&' | '#' | '%' => plain.push(c),
                    '.' | '?' | '!' => plain.push(c),
                    '*' => {
                        flush(b, &mut plain);
                        b.words("\n", false);
                    }
                    ' ' | '\t' | '\n' => plain.push(' '),
                    '\'' | '`' | '^' | '"' | '~' | ',' | '=' => {
                        // `@'e` or `@'{e}`.
                        let r = &text[i..];
                        let (base, n) = match braced(r) {
                            Some((inner, n)) => (inner.to_owned(), n),
                            None => {
                                let n = r.chars().next().map_or(0, char::len_utf8);
                                (r[..n].to_owned(), n)
                            }
                        };
                        plain.push_str(&accent(&c.to_string(), &base));
                        i += n;
                    }
                    _ => {}
                }
                continue;
            }
            let end = after
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(after.len());
            let name = &after[..end];
            i += end;
            let r = &text[i..];
            if name == "verb"
                && let Some(delim) = r.strip_prefix('{').and_then(|s| s.chars().next())
            {
                let body = &r[1 + delim.len_utf8()..];
                let close = format!("{delim}}}");
                if let Some(at) = body.find(&close) {
                    flush(b, &mut plain);
                    b.words(&body[..at], true);
                    i += 1 + delim.len_utf8() + at + close.len();
                    continue;
                }
            }
            let Some((inner, n)) = braced(r) else {
                // A command with no braces: a symbol written bare, or one
                // that says nothing here.
                if let Some(s) = symbol(name) {
                    plain.push_str(s);
                } else if name == "tab" {
                    plain.push(' ');
                } else if matches!(name, "u" | "v" | "H" | "ringaccent" | "dotaccent") {
                    let n = r.trim_start().chars().next().map_or(0, char::len_utf8);
                    let lead = r.len() - r.trim_start().len();
                    plain.push_str(&accent(name, &r[lead..lead + n]));
                    i += lead + n;
                }
                continue;
            };
            i += n;
            if let Some(s) = symbol(name) {
                plain.push_str(s);
                continue;
            }
            flush(b, &mut plain);
            self.command(name, inner, b);
        }
        flush(b, &mut plain);
        self.depth -= 1;
    }

    fn command(&mut self, name: &str, inner: &str, b: &mut Builder) {
        let a = args(inner);
        let first = a.first().cloned().unwrap_or_default();
        match name {
            "code" | "samp" | "kbd" | "key" | "env" | "file" | "command" | "option" | "t"
            | "indicateurl" | "clicksequence" | "verbatiminclude" => {
                b.look.code += 1;
                self.inline(inner, b);
                b.look.code -= 1;
            }
            "var" | "emph" | "i" | "dfn" | "cite" | "slanted" => {
                b.look.italic += 1;
                self.inline(inner, b);
                b.look.italic -= 1;
            }
            "strong" | "b" | "titlefont" => {
                b.look.bold += 1;
                self.inline(inner, b);
                b.look.bold -= 1;
            }
            "uref" | "url" => {
                let words = a
                    .get(2)
                    .or(a.get(1))
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&first)
                    .clone();
                b.look.link += 1;
                self.inline(&words, b);
                b.look.link -= 1;
            }
            "email" => {
                let words = a.get(1).filter(|s| !s.is_empty()).unwrap_or(&first).clone();
                b.look.link += 1;
                self.inline(&words, b);
                b.look.link -= 1;
            }
            "xref" | "pxref" | "ref" | "inforef" => {
                let words = a
                    .get(2)
                    .or(a.get(1))
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&first)
                    .clone();
                match name {
                    "xref" => b.folded("See "),
                    "pxref" => b.folded("see "),
                    _ => {}
                }
                b.look.link += 1;
                self.inline(&words, b);
                b.look.link -= 1;
            }
            "footnote" => {
                self.notes.push(inner.trim().to_owned());
                b.folded(&format!("[{}]", self.notes.len()));
            }
            "value" => {
                let v = self.values.get(inner.trim()).cloned().unwrap_or_default();
                self.inline(&v, b);
            }
            "image" => b.folded(&format!("🖼 {first}")),
            "abbr" | "acronym" => self.inline(&first, b),
            "w" => self.inline(&inner.replace(' ', "\u{a0}"), b),
            "anchor" | "cindex" | "findex" | "vindex" | "kindex" | "pindex" | "tindex"
            | "indexterm" | "errormsg" | "inlineraw" | "inlinefmt" => {}
            "dotless" if inner == "i" => b.folded("ı"),
            "dotless" if inner == "j" => b.folded("ȷ"),
            "u" | "v" | "H" | "ringaccent" | "dotaccent" | "ogonek" | "ubaraccent"
            | "udotaccent" | "tieaccent" => b.folded(&accent(name, inner)),
            "U" => {
                if let Some(c) = u32::from_str_radix(inner.trim(), 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    b.folded(&c.to_string());
                }
            }
            "inlinefmtifelse" => self.inline(a.get(2).map_or("", String::as_str), b),
            _ => {
                if self.expansions < MOST_EXPANSIONS
                    && let Some((params, body)) = self.macros.get(name).cloned()
                {
                    self.expansions += 1;
                    let mut expanded = body;
                    for (n, p) in params.iter().enumerate() {
                        let given = if params.len() == 1 {
                            inner.to_owned()
                        } else {
                            a.get(n).cloned().unwrap_or_default()
                        };
                        expanded = expanded.replace(&format!("\\{p}\\"), &given);
                    }
                    self.inline(&expanded, b);
                } else {
                    // `@sc`, `@r`, `@math`, `@sub`, `@asis` and the rest: their words.
                    self.inline(inner, b);
                }
            }
        }
    }

    fn words(&mut self, b: &mut Builder, text: &str) {
        self.inline(text, b);
    }

    fn heading(&mut self, b: &mut Builder, level: u8, text: &str) {
        b.heading(level);
        self.words(b, text);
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
            self.words(b, &format!("[{}] {note}", n + 1));
            b.flush();
        }
        b.look.quiet -= 1;
    }

    /// Where the `@end name` closing the block opened at `i` is: one of the
    /// same name inside closes first.
    fn end_of(lines: &[&str], i: usize, name: &str) -> usize {
        let mut depth = 0;
        for (k, line) in lines.iter().enumerate().skip(i + 1) {
            match line_command(line) {
                Some(("end", rest)) if rest.split_whitespace().next() == Some(name) => {
                    if depth == 0 {
                        return k;
                    }
                    depth -= 1;
                }
                Some((n, _)) if n == name => depth += 1,
                _ => {}
            }
        }
        lines.len()
    }

    fn blocks(&mut self, lines: &[&str], b: &mut Builder) {
        if self.depth >= MOST_DEPTH {
            crate::inline::flat(lines, b);
            return;
        }
        self.depth += 1;
        let mut i = 0;
        let mut para: Vec<&str> = Vec::new();
        while i < lines.len() && !b.full() && !self.done {
            let line = lines[i];
            let Some((name, rest)) = line_command(line) else {
                if line.trim().is_empty() {
                    self.paragraph(&mut para, b);
                } else if !line.starts_with("\\input") {
                    para.push(line);
                }
                i += 1;
                continue;
            };
            if let Some(env) = env_of(name) {
                self.paragraph(&mut para, b);
                let end = Self::end_of(lines, i, name);
                let inner = &lines[(i + 1).min(lines.len())..end.min(lines.len())];
                self.env(env, name, rest, inner, b);
                i = end + 1;
                continue;
            }
            // `@item`, `@itemx`, `@tab`: read by the block they are in.
            i += 1;
            match name {
                "c"
                | "comment"
                | "node"
                | "setfilename"
                | "documentencoding"
                | "documentlanguage"
                | "paragraphindent"
                | "firstparagraphindent"
                | "exampleindent"
                | "setchapternewpage"
                | "finalout"
                | "headings"
                | "syncodeindex"
                | "synindex"
                | "defindex"
                | "defcodeindex"
                | "dircategory"
                | "alias"
                | "definfoenclose"
                | "contents"
                | "shortcontents"
                | "summarycontents"
                | "printindex"
                | "insertcopying"
                | "vskip"
                | "page"
                | "need"
                | "noindent"
                | "indent"
                | "refill"
                | "cindex"
                | "findex"
                | "vindex"
                | "kindex"
                | "pindex"
                | "tindex"
                | "end"
                | "allowcodebreaks"
                | "codequoteundirected"
                | "codequotebacktick"
                | "kbdinputstyle"
                | "frenchspacing"
                | "clickstyle"
                | "deftypefnnewline"
                | "evenheading"
                | "oddheading"
                | "everyheading"
                | "evenfooting"
                | "oddfooting"
                | "everyfooting"
                | "smallbook"
                | "afourpaper"
                | "pagesizes"
                | "footnotestyle"
                | "nodedescription"
                | "xrefautomaticsectiontitle"
                | "urefbreakstyle"
                | "hyphenation"
                | "bigskip"
                | "medskip"
                | "smallskip"
                | "hrule" => {}
                "bye" => self.done = true,
                "settitle" => {
                    self.paragraph(&mut para, b);
                    self.title = Some(rest.to_owned());
                    self.heading(b, 1, rest);
                }
                "top" => {
                    self.paragraph(&mut para, b);
                    if self.title.as_deref() != Some(rest) {
                        self.heading(b, 1, rest);
                    }
                }
                "chapter" | "unnumbered" | "appendix" | "majorheading" | "chapheading"
                | "centerchap" => {
                    self.paragraph(&mut para, b);
                    self.heading(b, 2, rest);
                }
                "section" | "unnumberedsec" | "appendixsec" | "appendixsection" | "heading" => {
                    self.paragraph(&mut para, b);
                    self.heading(b, 3, rest);
                }
                "subsection" | "unnumberedsubsec" | "appendixsubsec" | "subheading" => {
                    self.paragraph(&mut para, b);
                    self.heading(b, 4, rest);
                }
                "subsubsection" | "unnumberedsubsubsec" | "appendixsubsubsec" | "subsubheading" => {
                    self.paragraph(&mut para, b);
                    self.heading(b, 5, rest);
                }
                "title" if self.title.is_none() => {
                    self.title = Some(rest.to_owned());
                    self.heading(b, 1, rest);
                }
                "subtitle" | "author" => {
                    self.paragraph(&mut para, b);
                    b.flush();
                    b.look.quiet += 1;
                    self.words(b, rest);
                    b.look.quiet -= 1;
                    b.flush();
                }
                "set" => {
                    let (key, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                    self.values.insert(key.to_owned(), value.trim().to_owned());
                }
                "clear" => {
                    self.values.remove(rest.trim());
                }
                "include" => {
                    self.paragraph(&mut para, b);
                    b.caption(&format!("include: {rest}"));
                }
                "sp" => self.paragraph(&mut para, b),
                "center" | "exdent" => {
                    self.paragraph(&mut para, b);
                    para.push(rest);
                    self.paragraph(&mut para, b);
                }
                "image" | "caption" | "footnote" => para.push(line),
                _ => para.push(line),
            }
        }
        self.paragraph(&mut para, b);
        self.depth -= 1;
    }

    fn paragraph(&mut self, para: &mut Vec<&str>, b: &mut Builder) {
        if para.is_empty() {
            return;
        }
        b.flush();
        let text = para.join(" ");
        para.clear();
        self.words(b, &text);
        b.flush();
    }

    fn env(&mut self, env: Env, name: &str, rest: &str, inner: &[&str], b: &mut Builder) {
        match env {
            Env::Hidden => {
                // A macro is kept, to be called.
                if matches!(name, "macro" | "rmacro") {
                    let (mname, params) = match rest.split_once('{') {
                        Some((n, p)) => (n.trim(), p.trim_end_matches('}')),
                        None => (rest.trim(), ""),
                    };
                    let params: Vec<String> = params
                        .split(',')
                        .map(|p| p.trim().to_owned())
                        .filter(|p| !p.is_empty())
                        .collect();
                    self.macros
                        .insert(mname.to_owned(), (params, inner.join("\n")));
                }
                // The title page's title, when nothing else gave one.
                if name == "titlepage" {
                    for line in inner {
                        if let Some(("title", t)) = line_command(line)
                            && self.title.is_none()
                        {
                            self.title = Some(t.to_owned());
                            self.heading(b, 1, t);
                        }
                    }
                }
            }
            Env::Through => {
                let shown = match name {
                    "ifset" => self.values.contains_key(rest.trim()),
                    "ifclear" => !self.values.contains_key(rest.trim()),
                    _ => true,
                };
                if shown {
                    self.blocks(inner, b);
                }
            }
            Env::Code => {
                if name == "verbatim" {
                    b.code_block(&inner.join("\n"));
                } else {
                    // Its commands read, its words as they are.
                    let mut plain = Builder::default();
                    let joined = inner.join("\n");
                    plain.verbatim = true;
                    self.inline(&joined, &mut plain);
                    let flow = plain.finish();
                    let code: String = flow
                        .blocks
                        .iter()
                        .filter_map(|b| match b {
                            scour_flow::Block::Para(p) => Some(p.text()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    b.code_block(&code);
                }
            }
            Env::Lines => {
                b.quote();
                for part in inner
                    .split(|l| l.trim().is_empty())
                    .filter(|p| !p.is_empty())
                {
                    b.flush();
                    for (n, line) in part.iter().enumerate() {
                        if n > 0 {
                            b.words("\n", false);
                        }
                        self.words(b, line);
                    }
                    b.flush();
                }
                b.end_quote();
            }
            Env::Quote => {
                b.quote();
                if !rest.is_empty() {
                    b.caption(rest);
                }
                self.blocks(inner, b);
                b.end_quote();
            }
            Env::Bullets | Env::Numbers => {
                let first = (env == Env::Numbers).then(|| rest.trim().parse().unwrap_or(1));
                b.list(first);
                for item in items(inner) {
                    b.item();
                    let mut lines = vec![item.0];
                    lines.extend(item.1);
                    self.blocks(&lines, b);
                }
                b.end_list();
            }
            Env::Terms => {
                // `@table @code`: each term in that command.
                let wrap = rest.trim().trim_start_matches('@');
                for (term, body) in terms(inner) {
                    for t in term {
                        b.flush();
                        b.look.bold += 1;
                        if wrap.is_empty() || wrap == "asis" {
                            self.words(b, t);
                        } else {
                            self.words(b, &format!("@{wrap}{{{t}}}"));
                        }
                        b.look.bold -= 1;
                        b.flush();
                    }
                    b.quote();
                    self.blocks(&body, b);
                    b.end_quote();
                }
            }
            Env::Columns => self.multitable(inner, b),
            Env::Definition => {
                // `@deffn Command forward-word count`: the category, then the
                // signature; `@defunx` lines add signatures.
                let mut signatures = vec![rest.to_owned()];
                let mut k = 0;
                while let Some((n, r)) = inner.get(k).and_then(|l| line_command(l)) {
                    if !(n.starts_with("def") && n.ends_with('x')) {
                        break;
                    }
                    signatures.push(r.to_owned());
                    k += 1;
                }
                for s in signatures {
                    let shown = definition(name, &s);
                    b.flush();
                    b.look.bold += 1;
                    b.look.code += 1;
                    self.words(b, &shown);
                    b.look.code -= 1;
                    b.look.bold -= 1;
                    b.flush();
                }
                b.quote();
                self.blocks(&inner[k..], b);
                b.end_quote();
            }
        }
    }

    fn multitable(&mut self, inner: &[&str], b: &mut Builder) {
        let mut rows: Vec<(bool, Vec<String>)> = Vec::new();
        for line in inner {
            let head = match line_command(line) {
                Some(("headitem", r)) => Some((true, r)),
                Some(("item", r)) => Some((false, r)),
                _ => None,
            };
            match head {
                Some((h, r)) => rows.push((h, split_tabs(r))),
                None => {
                    // A line going on with the last cell, or another cell.
                    if let Some((_, cells)) = rows.last_mut() {
                        let more = split_tabs(line);
                        let mut more = more.into_iter();
                        if let (Some(last), Some(first)) = (cells.last_mut(), more.next())
                            && !first.is_empty()
                        {
                            last.push(' ');
                            last.push_str(&first);
                        }
                        cells.extend(more);
                    }
                }
            }
        }
        if rows.is_empty() || !b.table(Vec::new()) {
            return;
        }
        for (head, cells) in rows {
            b.row(head);
            for cell in cells {
                b.cell();
                self.words(b, &cell);
            }
        }
        b.end_table();
    }
}

fn flush(b: &mut Builder, plain: &mut String) {
    if !plain.is_empty() {
        b.folded(plain);
        plain.clear();
    }
}

/// A multitable row's cells, `@tab` between them.
fn split_tabs(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find("@tab") {
        let after = &rest[at + 4..];
        if after.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            break;
        }
        out.push(rest[..at].trim().to_owned());
        rest = after;
    }
    out.push(rest.trim().to_owned());
    out
}

/// An `@itemize` or `@enumerate`'s items: each `@item`'s words and the
/// lines under it.
fn items<'a>(inner: &[&'a str]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut out: Vec<(&'a str, Vec<&'a str>)> = Vec::new();
    let mut depth = 0;
    for line in inner {
        let cmd = line_command(line);
        match cmd {
            Some((n, _)) if env_of(n).is_some() => depth += 1,
            Some(("end", _)) => depth -= 1,
            _ => {}
        }
        if depth == 0
            && let Some(("item", rest)) = cmd
        {
            out.push((rest, Vec::new()));
            continue;
        }
        if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

/// A `@table`'s entries: the terms an `@item` and its `@itemx` give, and
/// the lines under them.
fn terms<'a>(inner: &[&'a str]) -> Vec<(Vec<&'a str>, Vec<&'a str>)> {
    let mut out: Vec<(Vec<&'a str>, Vec<&'a str>)> = Vec::new();
    let mut depth = 0;
    for line in inner {
        let cmd = line_command(line);
        match cmd {
            Some((n, _)) if env_of(n).is_some() => depth += 1,
            Some(("end", _)) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            match cmd {
                Some(("item", rest)) => {
                    out.push((vec![rest], Vec::new()));
                    continue;
                }
                Some(("itemx", rest)) => {
                    if let Some((t, body)) = out.last_mut()
                        && body.iter().all(|l| l.trim().is_empty())
                    {
                        t.push(rest);
                        continue;
                    }
                }
                _ => {}
            }
        }
        if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

/// A definition's line as shown: `@deffn Command forward-word count` as
/// `forward-word count`, with its category after.
fn definition(name: &str, line: &str) -> String {
    // The words, braces keeping a category of more than one together.
    let mut words: Vec<String> = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        if let Some((inner, n)) = braced(rest) {
            words.push(inner.to_owned());
            rest = rest[n..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            words.push(rest[..end].to_owned());
            rest = rest[end..].trim_start();
        }
    }
    // Which of them is the category: `@deffn` and `@deftypefn` have one.
    let has_category = matches!(
        name,
        "deffn"
            | "deftypefn"
            | "defvr"
            | "deftypevr"
            | "deftp"
            | "defop"
            | "deftypeop"
            | "defcv"
            | "deftypecv"
    );
    if has_category && words.len() > 1 {
        let category = words.remove(0);
        format!("{} — {category}", words.join(" "))
    } else {
        words.join(" ")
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

    fn texts(flow: &Flow) -> Vec<String> {
        paras(flow).iter().map(|p| p.text()).collect()
    }

    #[test]
    fn a_manual_in_its_commands() {
        let texi = "\\input texinfo\n@settitle Kılavuz\n@set SÜRÜM 2.1\n@macro vurgu{metin}\n@strong{\\metin\\}\n@end macro\n\
                    @node Top\n@top Kılavuz\n\n@menu\n* Giriş::\n@end menu\n\n@chapter Giriş\n\n\
                    Bir @code{kod} @emph{eğik} @vurgu{güçlü} @uref{https://x, bağ} @value{SÜRÜM} @dots{} \
                    @'e @,{c}@u{g} @@.@footnote{Not.}\n\n@example\nls -l @var{dizin}\n@end example\n\n\
                    @itemize @bullet\n@item\nbir\n@item iki\n@end itemize\n\n@table @code\n@item -a\n@itemx --all\nHepsi.\n@end table\n\n\
                    @multitable @columnfractions .5 .5\n@headitem Ad @tab Sayı\n@item elma @tab 3\n@end multitable\n\n\
                    @deffn Komut ileri-git sayı\nİleri gider.\n@end deffn\n\n@iftex\ngizli\n@end iftex\n@bye\nsonrası\n";
        let flow = flow(texi.as_bytes()).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!((p[0].heading, all[0].as_str()), (1, "Kılavuz"));
        assert_eq!((p[1].heading, all[1].as_str()), (2, "Giriş"));
        assert_eq!(all[2], "Bir kod eğik güçlü bağ 2.1 … é çğ @.[1]");
        let runs = &p[2].runs;
        assert!(runs.iter().any(|r| r.code && r.text == "kod"));
        assert!(runs.iter().any(|r| r.italic && r.text == "eğik"));
        assert!(runs.iter().any(|r| r.bold && r.text == "güçlü"));
        assert!(runs.iter().any(|r| r.underline && r.text == "bağ"));
        assert!(p[3].runs[0].code && all[3] == "ls -l dizin");
        assert_eq!((p[4].mark.as_str(), all[4].as_str()), ("•", "bir"));
        assert_eq!((p[5].mark.as_str(), all[5].as_str()), ("•", "iki"));
        assert_eq!(all[6], "-a");
        assert!(p[6].runs[0].code && p[6].runs[0].bold);
        assert_eq!(all[7], "--all");
        assert_eq!(all[8], "Hepsi.");
        let table = flow
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert!(table.rows[0].head);
        assert_eq!(table.rows[1].cells[1].paras[0].text(), "3");
        assert!(all.iter().any(|t| t == "ileri-git sayı — Komut"));
        assert!(all.iter().any(|t| t == "İleri gider."));
        assert!(
            !all.iter()
                .any(|t| t.contains("gizli") || t.contains("sonrası") || t.contains("Giriş::"))
        );
        assert_eq!(all.last().unwrap(), "[1] Not.");
    }
}
