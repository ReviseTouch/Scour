//! Documents written as XML — DocBook, FictionBook, OPML, JATS — as a
//! flow: the file read into a light tree (local names, the DOCTYPE's own
//! entities, the declared encoding), then walked with each format's table
//! of what its elements are — a section, a title, a paragraph, a list, a
//! quote, code, a table, a picture, a mark on words — so one walk draws
//! them all. pandoc's readers' test documents are the reference.

use std::collections::HashMap;

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use scour_flow::Flow;

use crate::build::Builder;
use crate::inline::MOST_DEPTH;

/// Elements read at most: past them, the rest of a huge file is not.
const MOST_NODES: usize = 200_000;

#[derive(Debug, Default, Clone)]
pub(crate) struct El {
    pub name: String,
    /// Attributes by local name: `xlink:href` is `href`.
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

#[derive(Debug, Clone)]
pub(crate) enum Node {
    El(El),
    Text(String),
}

impl El {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&El> {
        self.kids.iter().find_map(|k| match k {
            Node::El(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// All its text, white space folded.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.collect(&mut out);
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// All its text as written.
    fn raw(&self) -> String {
        let mut out = String::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut String) {
        for k in &self.kids {
            match k {
                Node::Text(t) => out.push_str(t),
                Node::El(e) => e.collect(out),
            }
        }
    }

    /// A person's name as said: given names before the family's.
    fn person(&self) -> String {
        let find = |names: &[&str]| -> Option<String> {
            let mut stack = vec![self];
            while let Some(e) = stack.pop() {
                for k in &e.kids {
                    if let Node::El(c) = k {
                        if names.contains(&c.name.as_str()) {
                            return Some(c.text());
                        }
                        stack.push(c);
                    }
                }
            }
            None
        };
        let given = find(&["firstname", "given-names", "first-name", "givenname"]);
        let middle = find(&["middle-name", "othername"]);
        let family = find(&["surname", "last-name"]);
        let parts: Vec<String> = [given, middle, family]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            self.text()
        } else {
            parts.join(" ")
        }
    }
}

/// The local part of a name: `db:para` is `para`.
fn local(name: &str) -> String {
    match name.rsplit_once(':') {
        Some((_, l)) => l.to_owned(),
        None => name.to_owned(),
    }
}

/// The text of the bytes, in the encoding their declaration names.
fn decoded(bytes: &[u8]) -> String {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_ascii_lowercase();
    let named = head
        .split("encoding=")
        .nth(1)
        .and_then(|r| r.trim_start_matches(['"', '\'']).split(['"', '\'']).next())
        .unwrap_or("utf-8")
        .to_owned();
    match named.as_str() {
        "windows-1251" | "cp1251" => bytes.iter().map(|&b| cp1251(b)).collect(),
        "windows-1254" | "iso-8859-9" => scour_extract::cp1254_decode(bytes),
        "windows-1252" | "iso-8859-1" | "latin1" | "us-ascii" => bytes
            .iter()
            .map(|&b| scour_extract::cp1252_char(b))
            .collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Windows-1251, the Cyrillic code page FictionBook is often written in.
fn cp1251(b: u8) -> char {
    const HIGH: [char; 64] = [
        'Ђ', 'Ѓ', '‚', 'ѓ', '„', '…', '†', '‡', '€', '‰', 'Љ', '‹', 'Њ', 'Ќ', 'Ћ', 'Џ', 'ђ', '‘',
        '’', '“', '”', '•', '–', '—', '\u{fffd}', '™', 'љ', '›', 'њ', 'ќ', 'ћ', 'џ', '\u{a0}', 'Ў',
        'ў', 'Ј', '¤', 'Ґ', '¦', '§', 'Ё', '©', 'Є', '«', '¬', '\u{ad}', '®', 'Ї', '°', '±', 'І',
        'і', 'ґ', 'µ', '¶', '·', 'ё', '№', 'є', '»', 'ј', 'Ѕ', 'ѕ', 'ї',
    ];
    match b {
        0..=0x7f => b as char,
        0x80..=0xbf => HIGH[(b - 0x80) as usize],
        _ => char::from_u32(0x410 + u32::from(b - 0xc0)).unwrap_or('\u{fffd}'),
    }
}

/// The entities a DOCTYPE's internal subset defines: `<!ENTITY GHC "GHC">`.
fn entities(doctype: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = doctype;
    while let Some(at) = rest.find("<!ENTITY") {
        rest = &rest[at + 8..];
        let t = rest.trim_start();
        if t.starts_with('%') {
            continue;
        }
        let end = t.find(char::is_whitespace).unwrap_or(t.len());
        let name = &t[..end];
        let after = t[end..].trim_start();
        if let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'')
            && let Some(close) = after[1..].find(q)
        {
            out.insert(name.to_owned(), after[1..1 + close].to_owned());
        }
    }
    out
}

/// The document's tree, its root element.
pub(crate) fn tree(bytes: &[u8]) -> Result<El, String> {
    let text = decoded(bytes);
    let mut reader = quick_xml::Reader::from_str(&text);
    reader.config_mut().check_end_names = false;
    let mut stack = vec![El::default()];
    let mut nodes = 0usize;
    let mut defined = HashMap::new();
    let element = |e: &BytesStart<'_>| El {
        name: local(e.name().as_ref()),
        attrs: e
            .attributes()
            .with_checks(false)
            .flatten()
            .map(|a| {
                let value = a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .unwrap_or_else(|_| a.value.to_string());
                (local(a.key.as_ref()), value)
            })
            .collect(),
        kids: Vec::new(),
    };
    let push_text = |stack: &mut Vec<El>, t: &str| {
        let top = stack.last_mut().expect("the root is never popped");
        match top.kids.last_mut() {
            Some(Node::Text(last)) => last.push_str(t),
            _ => top.kids.push(Node::Text(t.to_owned())),
        }
    };
    loop {
        let event = match reader.read_event() {
            Ok(e) => e,
            // A broken end is read as far as it went.
            Err(_) if nodes > 0 => break,
            Err(e) => return Err(e.to_string()),
        };
        if nodes >= MOST_NODES && matches!(event, Event::Start(_) | Event::Empty(_)) {
            break;
        }
        match event {
            Event::Start(e) => {
                nodes += 1;
                if stack.len() > MOST_DEPTH * 4 {
                    break;
                }
                stack.push(element(&e));
            }
            Event::Empty(e) => {
                nodes += 1;
                let el = element(&e);
                stack.last_mut().expect("root").kids.push(Node::El(el));
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let el = stack.pop().expect("more than the root");
                    stack.last_mut().expect("root").kids.push(Node::El(el));
                }
            }
            Event::Text(t) => push_text(&mut stack, &t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(c) => push_text(&mut stack, &c.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(r) => {
                let name = r.xml_content(XmlVersion::Implicit1_0);
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match quick_xml::escape::resolve_predefined_entity(&name) {
                        Some(s) => s.to_owned(),
                        None => defined
                            .get(name.as_ref())
                            .cloned()
                            .or_else(|| {
                                // An HTML name a DTD would have given.
                                let html = crate::html::decode(&format!("&{name};")).into_owned();
                                (html != format!("&{name};")).then_some(html)
                            })
                            .unwrap_or_default(),
                    },
                };
                push_text(&mut stack, &resolved);
            }
            Event::DocType(d) => {
                defined = entities(&d.xml_content(XmlVersion::Implicit1_0));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        let el = stack.pop().expect("more than the root");
        stack.last_mut().expect("root").kids.push(Node::El(el));
    }
    let root = stack.pop().unwrap_or_default();
    root.kids
        .into_iter()
        .find_map(|k| match k {
            Node::El(e) => Some(e),
            Node::Text(_) => None,
        })
        .ok_or_else(|| "no element in it".to_owned())
}

/// What an element is, to the walk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// Not drawn, nor what is inside it.
    Skip,
    /// Not drawn itself; what is inside it is.
    Through,
    /// A block of no look of its own: what is before and after it is apart.
    Block,
    /// A section: titles inside it sit a level below its parent's.
    Section,
    /// A title: a heading in a section, a caption elsewhere.
    Title,
    Heading(u8),
    Para,
    List(bool),
    Item,
    /// A description list's term, bold over its definition.
    Term,
    Definition,
    Quote,
    Admonition(&'static str),
    Code,
    /// A small line of what it says, quietly: an author, a date, a caption.
    Caption,
    /// A person, given names first.
    Person,
    Attribution,
    Table,
    HeadRows,
    Row,
    Cell,
    /// A picture by the attribute naming it.
    Picture(&'static str),
    Bold,
    Italic,
    Mono,
    Underline,
    Strike,
    /// Words of no look: sub- and superscript, spans.
    Plain,
    /// A link: its words, or the attribute's value without words.
    Link(&'static str),
    /// Words in quotation marks.
    Quoted,
    Footnote,
    Break,
    /// A line of a poem: its own line.
    Line,
}

pub(crate) struct Walk<'a> {
    pub role: &'a dyn Fn(&El, Option<&El>) -> Role,
    /// Pictures carried in the document, by id.
    pub pictures: HashMap<String, Vec<u8>>,
    /// Sections deep, now, and where the first is.
    pub level: usize,
    notes: Vec<El>,
    depth: usize,
    /// Inside a heading or a caption: blocks are words.
    inline_only: bool,
    in_head: bool,
}

impl<'a> Walk<'a> {
    pub fn new(role: &'a dyn Fn(&El, Option<&El>) -> Role, level: usize) -> Self {
        Walk {
            role,
            pictures: HashMap::new(),
            level,
            notes: Vec::new(),
            depth: 0,
            inline_only: false,
            in_head: false,
        }
    }

    pub fn finish(mut self, mut b: Builder) -> Flow {
        b.flush();
        let notes = std::mem::take(&mut self.notes);
        if !notes.is_empty() {
            b.rule();
            b.look.quiet += 1;
            for (n, note) in notes.iter().enumerate() {
                b.flush();
                b.folded(&format!("[{}] ", n + 1));
                self.inline_only = true;
                self.kids(note, &mut b);
                self.inline_only = false;
                b.flush();
            }
            b.look.quiet -= 1;
        }
        b.finish()
    }

    pub fn kids(&mut self, el: &El, b: &mut Builder) {
        for k in &el.kids {
            match k {
                Node::Text(t) => b.folded(t),
                Node::El(e) => self.el(e, Some(el), b),
            }
            if b.full() {
                break;
            }
        }
    }

    fn look(b: &mut Builder, role: Role, on: bool) {
        let n = match role {
            Role::Bold => &mut b.look.bold,
            Role::Italic => &mut b.look.italic,
            Role::Mono => &mut b.look.code,
            Role::Underline => &mut b.look.underline,
            Role::Strike => &mut b.look.strike,
            Role::Link(_) => &mut b.look.link,
            _ => return,
        };
        *n = if on {
            n.saturating_add(1)
        } else {
            n.saturating_sub(1)
        };
    }

    pub fn el(&mut self, el: &El, parent: Option<&El>, b: &mut Builder) {
        if self.depth >= MOST_DEPTH * 2 {
            b.folded(&el.text());
            return;
        }
        self.depth += 1;
        let mut role = (self.role)(el, parent);
        // In a heading or a caption, a block is its words, a space apart.
        if self.inline_only
            && matches!(
                role,
                Role::Para
                    | Role::Block
                    | Role::Section
                    | Role::Quote
                    | Role::List(_)
                    | Role::Item
                    | Role::Term
                    | Role::Definition
                    | Role::Admonition(_)
                    | Role::Caption
                    | Role::Title
                    | Role::Heading(_)
                    | Role::Line
            )
        {
            b.folded(" ");
            role = Role::Through;
        }
        match role {
            Role::Skip => {}
            Role::Through => self.kids(el, b),
            Role::Block | Role::Para => {
                b.flush();
                self.kids(el, b);
                b.flush();
            }
            Role::Section => {
                b.flush();
                self.level += 1;
                self.kids(el, b);
                self.level -= 1;
                b.flush();
            }
            Role::Title | Role::Heading(_) => {
                let parent_role = parent.map(|p| (self.role)(p, None));
                // A section's title, or its `info`'s, which is the same.
                let of_section = parent_role == Some(Role::Section)
                    || parent.is_some_and(|p| p.name.ends_with("info"));
                let level = match role {
                    Role::Heading(l) => Some(l),
                    _ if of_section => Some(self.level.clamp(1, 6) as u8),
                    _ => None,
                };
                match level {
                    Some(level) => {
                        b.heading(level);
                        self.inline_only = true;
                        self.kids(el, b);
                        self.inline_only = false;
                        b.end_heading();
                    }
                    None => self.caption(el, b),
                }
            }
            Role::Caption => self.caption(el, b),
            Role::Person => {
                b.flush();
                b.look.quiet += 1;
                b.folded(&el.person());
                b.look.quiet -= 1;
                b.flush();
            }
            Role::Attribution => {
                b.flush();
                b.look.quiet += 1;
                b.folded("— ");
                self.inline_only = true;
                self.kids(el, b);
                self.inline_only = false;
                b.look.quiet -= 1;
                b.flush();
            }
            Role::List(numbered) => {
                b.list(numbered.then_some(1));
                self.kids(el, b);
                b.end_list();
            }
            Role::Item => {
                b.item();
                self.kids(el, b);
                b.flush();
            }
            Role::Term => {
                b.flush();
                b.look.bold += 1;
                self.kids(el, b);
                b.look.bold -= 1;
                b.flush();
            }
            Role::Definition | Role::Quote => {
                b.quote();
                self.kids(el, b);
                b.end_quote();
            }
            Role::Admonition(said) => {
                b.quote();
                b.caption(said);
                self.kids(el, b);
                b.end_quote();
            }
            Role::Code => {
                let raw = el.raw();
                b.code_block(raw.trim_matches('\n'));
            }
            Role::Table => {
                if b.table(Vec::new()) {
                    let head = self.in_head;
                    self.in_head = false;
                    self.kids(el, b);
                    self.in_head = head;
                    b.end_table();
                } else {
                    self.kids(el, b);
                }
            }
            Role::HeadRows => {
                let was = self.in_head;
                self.in_head = true;
                self.kids(el, b);
                self.in_head = was;
            }
            Role::Row => {
                let heading = self.in_head
                    || (el
                        .kids
                        .iter()
                        .any(|k| matches!(k, Node::El(c) if c.name == "th"))
                        && el
                            .kids
                            .iter()
                            .all(|k| !matches!(k, Node::El(c) if c.name == "td")));
                b.row(heading);
                self.kids(el, b);
            }
            Role::Cell => {
                b.cell();
                if let Some(span) = el
                    .attr("colspan")
                    .and_then(|s| s.parse::<u32>().ok())
                    .or_else(|| el.attr("namest").and(Some(1)))
                {
                    b.span(span);
                }
                self.kids(el, b);
            }
            Role::Picture(attr) => {
                let name = el.attr(attr).unwrap_or("");
                let id = name.trim_start_matches('#');
                match self.pictures.get(id) {
                    Some(bytes) if !self.inline_only => {
                        let bytes = bytes.clone();
                        if !b.picture(&bytes, None) {
                            b.folded(&format!(" ▣ {id} "));
                        }
                    }
                    _ => {
                        let alt = el.attr("alt").or_else(|| el.attr("title")).unwrap_or(id);
                        b.folded(&format!(" ▣ {alt} "));
                    }
                }
            }
            Role::Bold
            | Role::Italic
            | Role::Mono
            | Role::Underline
            | Role::Strike
            | Role::Plain => {
                Self::look(b, role, true);
                self.kids(el, b);
                Self::look(b, role, false);
            }
            Role::Link(attr) => {
                Self::look(b, role, true);
                if el.kids.iter().any(|k| match k {
                    Node::Text(t) => !t.trim().is_empty(),
                    Node::El(_) => true,
                }) {
                    self.kids(el, b);
                } else if let Some(target) = el.attr(attr) {
                    b.folded(target);
                }
                Self::look(b, role, false);
            }
            Role::Quoted => {
                b.folded("“");
                self.kids(el, b);
                b.folded("”");
            }
            Role::Footnote => {
                self.notes.push(el.clone());
                b.folded(&format!("[{}]", self.notes.len()));
            }
            Role::Break => b.words("\n", false),
            Role::Line => {
                if b.has_words() {
                    b.words("\n", false);
                }
                self.kids(el, b);
            }
        }
        self.depth -= 1;
    }

    fn caption(&mut self, el: &El, b: &mut Builder) {
        b.flush();
        b.look.quiet += 1;
        self.inline_only = true;
        self.kids(el, b);
        self.inline_only = false;
        b.look.quiet -= 1;
        b.flush();
    }
}

/// DocBook, 4 and 5.
pub fn docbook(bytes: &[u8]) -> Result<Flow, String> {
    let root = tree(bytes)?;
    let role = |e: &El, parent: Option<&El>| -> Role {
        let p = parent.map_or("", |p| p.name.as_str());
        match e.name.as_str() {
            "article" | "book" | "part" | "chapter" | "appendix" | "preface" | "section"
            | "sect1" | "sect2" | "sect3" | "sect4" | "sect5" | "simplesect" | "refentry"
            | "refsect1" | "refsect2" | "refsect3" | "refsection" | "glossary" | "bibliography"
            | "colophon" | "dedication" | "acknowledgements" | "partintro" | "reference"
            | "set" => Role::Section,
            "title" => Role::Title,
            "subtitle" | "titleabbrev" | "date" | "pubdate" | "releaseinfo" | "edition" => {
                if p.ends_with("info") {
                    Role::Caption
                } else {
                    Role::Title
                }
            }
            "info" | "articleinfo" | "bookinfo" | "chapterinfo" | "sectioninfo" | "sect1info"
            | "sect2info" | "prefaceinfo" | "appendixinfo" | "refentryinfo" | "authorgroup"
            | "tgroup" | "tbody" | "tfoot" | "figure" | "informalfigure" | "example"
            | "informalexample" | "mediaobject" | "inlinemediaobject" | "imageobject"
            | "phrase" | "glossentry" | "varlistentry" | "procedure" | "refnamediv"
            | "refsynopsisdiv" | "bridgehead" => Role::Through,
            "author" | "editor" | "othercredit" | "personname" | "corpauthor" => Role::Person,
            "copyright" | "legalnotice" | "revhistory" | "keywordset" | "subjectset"
            | "publisher" | "abbrev" | "indexterm" | "remark" | "anchor" | "textobject"
            | "biblioid" | "productname" | "productnumber" | "authorinitials" | "orgname"
            | "affiliation" | "address"
                if p.ends_with("info") || e.name != "address" =>
            {
                Role::Skip
            }
            "abstract" => Role::Quote,
            "para" | "simpara" | "formalpara" | "refpurpose" | "refname" => Role::Para,
            "itemizedlist" | "simplelist" => Role::List(false),
            "orderedlist" | "stepalternatives" => Role::List(true),
            "listitem" if p == "varlistentry" => Role::Definition,
            "listitem" | "member" | "step" | "substep" => Role::Item,
            "variablelist" | "glosslist" => Role::Block,
            "term" | "glossterm" if p == "varlistentry" || p == "glossentry" => Role::Term,
            "glossdef" => Role::Definition,
            "programlisting" | "screen" | "literallayout" | "synopsis" | "address"
            | "funcsynopsis" | "cmdsynopsis" => Role::Code,
            "blockquote" | "epigraph" | "sidebar" => Role::Quote,
            "attribution" => Role::Attribution,
            "note" => Role::Admonition("Note"),
            "warning" => Role::Admonition("Warning"),
            "tip" => Role::Admonition("Tip"),
            "important" => Role::Admonition("Important"),
            "caution" => Role::Admonition("Caution"),
            "table" | "informaltable" => Role::Table,
            "thead" => Role::HeadRows,
            "row" | "tr" => Role::Row,
            "entry" | "td" | "th" => Role::Cell,
            "imagedata" => Role::Picture("fileref"),
            "caption" => Role::Caption,
            "footnote" => Role::Footnote,
            "emphasis" => match e.attr("role") {
                Some("bold" | "strong") => Role::Bold,
                Some("underline") => Role::Underline,
                Some("strikethrough" | "strike") => Role::Strike,
                _ => Role::Italic,
            },
            "strong" => Role::Bold,
            "literal" | "code" | "command" | "filename" | "option" | "varname" | "function"
            | "parameter" | "userinput" | "computeroutput" | "classname" | "constant" | "envar"
            | "systemitem" | "markup" | "tag" | "prompt" | "keycap" | "methodname" | "property"
            | "type" | "uri" | "returnvalue" | "token" | "symbol" | "literal-block" => Role::Mono,
            "replaceable" | "citetitle" | "firstterm" | "foreignphrase" | "wordasword" => {
                Role::Italic
            }
            "link" => Role::Link("href"),
            "ulink" => Role::Link("url"),
            "xref" => Role::Link("linkend"),
            "email" => Role::Link(""),
            "quote" => Role::Quoted,
            "superscript" | "subscript" => Role::Plain,
            "lineannotation" => Role::Italic,
            _ => Role::Through,
        }
    };
    let mut w = Walk::new(&role, 0);
    let mut b = Builder::default();
    w.el(&root, None, &mut b);
    Ok(w.finish(b))
}

/// FictionBook 2: the title, the sections, poems, and the pictures it carries.
pub fn fb2(bytes: &[u8]) -> Result<Flow, String> {
    let root = tree(bytes)?;
    if root.name != "FictionBook" {
        return Err("not a FictionBook".into());
    }
    let role = |e: &El, parent: Option<&El>| -> Role {
        let p = parent.map_or("", |p| p.name.as_str());
        match e.name.as_str() {
            "FictionBook" | "description" | "title-info" | "src-title-info" => Role::Through,
            "document-info" | "publish-info" | "custom-info" | "genre" | "lang" | "src-lang"
            | "keywords" | "sequence" | "coverpage" | "binary" | "stylesheet" | "id"
            | "program-used" | "src-url" | "src-ocr" | "version" | "history" | "translator"
                if e.name != "translator" || p == "title-info" =>
            {
                Role::Skip
            }
            "book-title" => Role::Heading(1),
            "author" if p == "title-info" => Role::Person,
            "date" if p == "title-info" => Role::Caption,
            "annotation" => Role::Quote,
            "body" => Role::Block,
            "section" => Role::Section,
            "title" => Role::Title,
            "subtitle" => Role::Term,
            "p" => Role::Para,
            "empty-line" => Role::Block,
            "epigraph" | "cite" | "poem" => Role::Quote,
            "stanza" => Role::Para,
            "v" => Role::Line,
            "text-author" => Role::Attribution,
            "strong" => Role::Bold,
            "emphasis" => Role::Italic,
            "strikethrough" => Role::Strike,
            "code" => Role::Mono,
            "sup" | "sub" | "style" => Role::Plain,
            "a" => Role::Link("href"),
            "image" => Role::Picture("href"),
            "table" => Role::Table,
            "tr" => Role::Row,
            "th" | "td" => Role::Cell,
            _ => Role::Through,
        }
    };
    let mut w = Walk::new(&role, 1);
    // The pictures it carries, `<binary id="…">` in base64.
    for k in &root.kids {
        if let Node::El(e) = k
            && e.name == "binary"
            && let Some(id) = e.attr("id")
            && let Some(bytes) = scour_flow::decode(&e.text().replace(' ', ""))
        {
            w.pictures.insert(id.to_owned(), bytes);
        }
    }
    let mut b = Builder::default();
    w.el(&root, None, &mut b);
    Ok(w.finish(b))
}

/// JATS, a journal article: its title, authors and abstract, its sections,
/// figures, tables and references.
pub fn jats(bytes: &[u8]) -> Result<Flow, String> {
    let root = tree(bytes)?;
    let role = |e: &El, parent: Option<&El>| -> Role {
        let p = parent.map_or("", |p| p.name.as_str());
        match e.name.as_str() {
            "article" | "front" | "article-meta" | "title-group" | "contrib-group" | "body"
            | "back" | "table-wrap" | "fig" | "fig-group" | "table-wrap-group" | "def-item"
            | "app-group" | "mixed-citation" | "element-citation" | "named-content"
            | "styled-content" | "alternatives" | "license" => Role::Through,
            "journal-meta" | "processing-meta" | "permissions" | "article-categories"
            | "pub-date" | "history" | "funding-group" | "custom-meta-group" | "aff" | "volume"
            | "issue" | "fpage" | "lpage" | "elocation-id" | "article-id" | "self-uri"
            | "counts" | "author-notes" | "label" | "object-id" | "kwd-group"
            | "trans-title-group" => Role::Skip,
            "article-title" if p == "title-group" => Role::Heading(1),
            "subtitle" if p == "title-group" => Role::Caption,
            "contrib" => Role::Person,
            "abstract" | "trans-abstract" => Role::Quote,
            "sec" | "app" | "ack" | "ref-list" | "glossary" | "notes" => Role::Section,
            "title" => Role::Title,
            "p" => Role::Para,
            "list" => Role::List(matches!(
                e.attr("list-type"),
                Some("order")
                    | Some("alpha-lower")
                    | Some("alpha-upper")
                    | Some("roman-lower")
                    | Some("roman-upper")
            )),
            "list-item" | "ref" => Role::Item,
            "def-list" => Role::Block,
            "term" => Role::Term,
            "def" => Role::Definition,
            "disp-quote" | "boxed-text" | "statement" | "verse-group" => Role::Quote,
            "attrib" => Role::Attribution,
            "preformat" | "code" | "disp-formula" => Role::Code,
            "verse-line" => Role::Line,
            "caption" => Role::Caption,
            "table" => Role::Table,
            "thead" => Role::HeadRows,
            "tbody" | "tfoot" | "colgroup" | "col" => Role::Through,
            "tr" => Role::Row,
            "th" | "td" => Role::Cell,
            "graphic" | "inline-graphic" => Role::Picture("href"),
            "fn-group" => Role::Block,
            "fn" => Role::Para,
            "bold" => Role::Bold,
            "italic" => Role::Italic,
            "monospace" => Role::Mono,
            "underline" => Role::Underline,
            "strike" => Role::Strike,
            "sc" | "sup" | "sub" | "inline-formula" | "tex-math" | "string-name"
            | "person-group" => Role::Plain,
            "xref" => Role::Link("rid"),
            "ext-link" | "uri" => Role::Link("href"),
            "email" => Role::Link(""),
            "break" => Role::Break,
            _ => Role::Through,
        }
    };
    let mut w = Walk::new(&role, 1);
    let mut b = Builder::default();
    w.el(&root, None, &mut b);
    Ok(w.finish(b))
}

/// OPML, an outline: its title, and its outlines as nested lists, each
/// with its note.
pub fn opml(bytes: &[u8]) -> Result<Flow, String> {
    let root = tree(bytes)?;
    if root.name != "opml" {
        return Err("not an outline".into());
    }
    let mut b = Builder::default();
    if let Some(head) = root.child("head") {
        if let Some(title) = head.child("title") {
            b.heading(1);
            b.folded(&title.text());
            b.end_heading();
        }
        if let Some(owner) = head.child("ownerName") {
            b.caption(&owner.text());
        }
    }
    if let Some(body) = root.child("body") {
        outlines(body, &mut b, 0);
    }
    Ok(b.finish())
}

fn outlines(el: &El, b: &mut Builder, depth: usize) {
    let kids: Vec<&El> = el
        .kids
        .iter()
        .filter_map(|k| match k {
            Node::El(e) if e.name == "outline" => Some(e),
            _ => None,
        })
        .collect();
    if kids.is_empty() || depth >= MOST_DEPTH || b.full() {
        return;
    }
    b.list(None);
    for o in kids {
        b.item();
        // Its words may be HTML.
        let text = o.attr("text").or_else(|| o.attr("title")).unwrap_or("");
        match o
            .attr("url")
            .or_else(|| o.attr("htmlUrl"))
            .or_else(|| o.attr("xmlUrl"))
        {
            Some(_) => {
                b.look.link += 1;
                crate::html::read(text, b, &mut |_| None);
                b.look.link -= 1;
            }
            None => crate::html::read(text, b, &mut |_| None),
        }
        b.flush();
        // A note is Markdown, as the outliners that write it have it.
        if let Some(note) = o.attr("_note") {
            b.quote();
            crate::markdown::read(note, b);
            b.end_quote();
        }
        outlines(o, b, depth + 1);
    }
    b.end_list();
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
    fn docbook_sections_lists_code_and_entities() {
        let xml = r#"<?xml version="1.0"?>
<!DOCTYPE article [ <!ENTITY ad "Scour"> ]>
<article xmlns="http://docbook.org/ns/docbook" xmlns:xlink="http://www.w3.org/1999/xlink">
<info><title>Kılavuz</title><author><personname><firstname>Ada</firstname><surname>Lovelace</surname></personname></author></info>
<para>Bir <emphasis>eğik</emphasis> <emphasis role="bold">kalın</emphasis> <literal>kod</literal> &ad; <link xlink:href="https://x">bağ</link>.<footnote><para>Not.</para></footnote></para>
<section><title>Bölüm</title>
<itemizedlist><listitem><para>bir</para></listitem></itemizedlist>
<variablelist><varlistentry><term>Terim</term><listitem><para>Tanım.</para></listitem></varlistentry></variablelist>
<programlisting>fn main() {}</programlisting>
<note><para>Dikkat.</para></note>
<informaltable><tgroup cols="2"><thead><row><entry>Ad</entry><entry>Sayı</entry></row></thead>
<tbody><row><entry>elma</entry><entry>3</entry></row></tbody></tgroup></informaltable>
</section></article>"#;
        let flow = docbook(xml.as_bytes()).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!((p[0].heading, all[0].as_str()), (1, "Kılavuz"));
        assert_eq!(all[1], "Ada Lovelace");
        assert_eq!(all[2], "Bir eğik kalın kod Scour bağ.[1]");
        assert!(p[2].runs.iter().any(|r| r.italic && r.text == "eğik"));
        assert!(p[2].runs.iter().any(|r| r.bold && r.text == "kalın"));
        assert!(p[2].runs.iter().any(|r| r.code && r.text == "kod"));
        assert!(p[2].runs.iter().any(|r| r.underline && r.text == "bağ"));
        assert_eq!((p[3].heading, all[3].as_str()), (2, "Bölüm"));
        assert_eq!((p[4].mark.as_str(), all[4].as_str()), ("•", "bir"));
        assert!(p[5].runs[0].bold && all[5] == "Terim");
        assert_eq!(all[6], "Tanım.");
        assert!(p[7].runs[0].code && all[7] == "fn main() {}");
        assert_eq!((all[8].as_str(), all[9].as_str()), ("Note", "Dikkat."));
        let table = flow
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert!(table.rows[0].head && !table.rows[1].head);
        assert_eq!(all.last().unwrap(), "[1] Not.");
    }

    #[test]
    fn fictionbook_in_its_own_code_page_with_its_pictures() {
        let mut xml = br#"<?xml version="1.0" encoding="windows-1251"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
<description><title-info><book-title>"#.to_vec();
        xml.extend([0xCA, 0xED, 0xE8, 0xE3, 0xE0]); // Книга
        xml.extend(br##"</book-title><author><first-name>Lev</first-name><last-name>Tolstoy</last-name></author></title-info></description>
<body><section><title><p>Bir</p></title><p>Soz <emphasis>egik</emphasis>.</p>
<poem><stanza><v>dize bir</v><v>dize iki</v></stanza></poem><image l:href="#r"/></section></body>
<binary id="r" content-type="image/png">iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==</binary>
</FictionBook>"##);
        let flow = fb2(&xml).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!((p[0].heading, all[0].as_str()), (1, "Книга"));
        assert_eq!(all[1], "Lev Tolstoy");
        assert_eq!((p[2].heading, all[2].as_str()), (2, "Bir"));
        assert_eq!(all[3], "Soz egik.");
        assert_eq!(all[4], "dize bir\ndize iki");
        assert!(flow.blocks.iter().any(|b| matches!(b, Block::Picture(_))));
    }

    #[test]
    fn jats_and_opml() {
        let xml = r#"<article><front><article-meta><title-group><article-title>Makale</article-title></title-group>
<contrib-group><contrib><name><surname>Lovelace</surname><given-names>Ada</given-names></name></contrib></contrib-group>
<abstract><p>Özet.</p></abstract></article-meta></front>
<body><sec><title>Giriş</title><p>Bir <italic>eğik</italic> <xref rid="r1">[1]</xref>.</p>
<list list-type="order"><list-item><p>ilk</p></list-item></list></sec></body></article>"#;
        let all = texts(&jats(xml.as_bytes()).unwrap());
        assert_eq!(
            all,
            [
                "Makale",
                "Ada Lovelace",
                "Özet.",
                "Giriş",
                "Bir eğik [1].",
                "ilk"
            ]
        );
        let opml_xml = r#"<opml version="2.0"><head><title>Ana hat</title></head><body>
<outline text="Bir &lt;b&gt;kalın&lt;/b&gt;" _note="Not *eğik*."><outline text="Alt"/></outline></body></opml>"#;
        let flow = opml(opml_xml.as_bytes()).unwrap();
        let p = paras(&flow);
        let all = texts(&flow);
        assert_eq!(all, ["Ana hat", "Bir kalın", "Not eğik.", "Alt"]);
        assert!(p[1].runs.iter().any(|r| r.bold && r.text == "kalın"));
        assert!(p[2].runs.iter().any(|r| r.italic && r.text == "eğik"));
        assert!(p[3].indent > p[1].indent);
    }
}
