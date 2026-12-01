//! A UDF's `content.xml` read into blocks: paragraphs of styled runs,
//! tables, page breaks, the header and the footer. One text buffer holds
//! every word; each leaf names its slice by UTF-16 offset. Attributes are
//! resolved as the editor resolves them — the element's own, then its
//! `resolver` style's chain, then the paragraph's for a run — so a paragraph
//! marked bold is bold in every run that says nothing.
//!
//! Lenient where the editor is strict: an element not known is passed over,
//! an attribute not understood is a default. A page that is roughly right is
//! the point; `Colpan` is where a page exactly right is made.

use std::collections::HashMap;

use base64::Engine as _;

/// The page, in points.
#[derive(Debug, Clone, Copy)]
pub struct PageSetup {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub header_offset: f32,
    pub footer_offset: f32,
    /// Where a tab goes when no stop is set, in points.
    pub tab: f32,
}

/// What a run is drawn in.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// `#rrggbb`.
    pub color: String,
    /// `#rrggbb`, when a run is filled behind.
    pub background: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Run {
    Text(String, Style),
    Tab(Style),
    /// Base64 is decoded only to be sure it is a picture; the data URI is
    /// what is drawn.
    Image {
        uri: String,
        width: f32,
        height: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone)]
pub struct Para {
    pub align: Align,
    pub left: f32,
    pub right: f32,
    pub first: f32,
    pub above: f32,
    pub below: f32,
    /// Swing's factor: the line's height and this much of it again.
    pub spacing: f32,
    /// Tab stops, in points from the paragraph's left.
    pub tabs: Vec<f32>,
    /// The number or bullet, already written: `1.`, `a)`, `•`.
    pub marker: Option<String>,
    pub runs: Vec<Run>,
    /// The style of its end, for an empty paragraph's height.
    pub end: Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Border {
    None,
    Cell,
    Row,
    Table,
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub border: Border,
    pub background: Option<String>,
    pub padding: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Weights, as `columnSpans` says them; empty takes the table's.
    pub spans: Vec<f32>,
    pub border: Border,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub rows: Vec<Row>,
    pub spans: Vec<f32>,
}

#[derive(Debug, Clone)]
pub enum Block {
    Para(Para),
    Table(Table),
    PageBreak,
}

/// The page number a header or footer writes.
#[derive(Debug, Clone)]
pub struct PageNumber {
    pub before: String,
    pub after: String,
    pub separator: String,
    pub start: i64,
    pub total: bool,
    pub align: Align,
    pub hide_first: bool,
    pub style: Style,
}

#[derive(Debug, Clone, Default)]
pub struct Band {
    pub blocks: Vec<Block>,
    pub number: Option<PageNumber>,
}

#[derive(Debug, Clone)]
pub struct Doc {
    pub page: PageSetup,
    pub header: Band,
    pub footer: Band,
    pub body: Vec<Block>,
}

type Attrs = HashMap<String, String>;

struct Reader {
    text: Vec<u16>,
    styles: HashMap<String, Attrs>,
    /// The next number of each list, by id and level.
    counters: HashMap<(String, i64), i64>,
}

/// Read a `content.xml`.
pub fn read(xml: &str) -> Result<Doc, String> {
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(xml, opts).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "template" {
        return Err("not a UDF document: no <template>".into());
    }
    let child = |name: &str| root.children().find(|n| n.tag_name().name() == name);
    let text: Vec<u16> = child("content")
        .map(|c| {
            c.descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect::<String>()
        })
        .unwrap_or_default()
        .encode_utf16()
        .collect();
    let mut styles = HashMap::new();
    if let Some(s) = child("styles") {
        for st in s.children().filter(|n| n.tag_name().name() == "style") {
            if let Some(name) = st.attribute("name") {
                styles.insert(name.to_owned(), attrs_of(st));
            }
        }
    }
    let mut r = Reader {
        text,
        styles,
        counters: HashMap::new(),
    };
    let page = child("properties")
        .and_then(|p| p.children().find(|n| n.tag_name().name() == "pageFormat"))
        .map_or_else(
            || page_setup(&Attrs::new(), None),
            |n| {
                let tab = child("properties")
                    .and_then(|p| p.children().find(|n| n.tag_name().name() == "tabLength"))
                    .and_then(|t| t.attribute("length"))
                    .and_then(|v| v.trim().parse::<f32>().ok());
                page_setup(&attrs_of(n), tab)
            },
        );
    let mut out = Doc {
        page,
        header: Band::default(),
        footer: Band::default(),
        body: Vec::new(),
    };
    if let Some(elements) = child("elements") {
        for n in elements.children().filter(|n| n.is_element()) {
            match n.tag_name().name() {
                "header" => out.header = r.band(n),
                "footer" => out.footer = r.band(n),
                _ => r.block(n, &mut out.body, Border::None),
            }
        }
    }
    Ok(out)
}

fn attrs_of(n: roxmltree::Node) -> Attrs {
    n.attributes()
        .map(|a| (a.name().to_owned(), a.value().to_owned()))
        .collect()
}

fn page_setup(a: &Attrs, tab_cm: Option<f32>) -> PageSetup {
    let num = |k: &str, d: f32| {
        a.get(k)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(d)
    };
    // `mediaSizeName`: 1 is A4, and every real document says 1.
    let (w, h) = match a.get("mediaSizeName").map(String::as_str) {
        Some("2") => (419.5, 595.3),
        Some("3") => (612.0, 792.0),
        Some("4") => (515.9, 728.5),
        Some("5") => (612.0, 1008.0),
        _ => (595.3, 841.9),
    };
    let (w, h) = (num("paperWidth", w), num("paperHeight", h));
    let landscape = matches!(
        a.get("paperOrientation").map(String::as_str),
        Some("0" | "2")
    );
    let (w, h) = if landscape {
        (h.max(w), h.min(w))
    } else {
        (w.min(h), w.max(h))
    };
    PageSetup {
        width: w,
        height: h,
        left: num("leftMargin", 70.875),
        right: num("rightMargin", 70.875),
        top: num("topMargin", 70.875),
        bottom: num("bottomMargin", 70.875),
        header_offset: num("headerFOffset", 20.0),
        footer_offset: num("footerFOffset", 20.0),
        tab: tab_cm
            .filter(|t| *t > 0.05)
            .map_or(36.0, |cm| cm * 28.346_457),
    }
}

/// Whether an attribute says yes.
fn yes(v: Option<&String>) -> bool {
    v.is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// A signed Java ARGB as `#rrggbb`; None for one fully transparent.
fn color(v: &str) -> Option<String> {
    let n = v.trim().parse::<i64>().ok()? as i32 as u32;
    let (a, r, g, b) = (n >> 24, (n >> 16) & 0xFF, (n >> 8) & 0xFF, n & 0xFF);
    (a != 0).then(|| format!("#{r:02x}{g:02x}{b:02x}"))
}

impl Reader {
    /// An attribute, by any of its names, from `own`, then the `resolver`
    /// chain of `own`, then `rest` in order.
    fn find<'b>(&'b self, keys: &[&str], chain: &[&'b Attrs]) -> Option<&'b String> {
        for a in chain {
            let mut at: Option<&Attrs> = Some(a);
            let mut hops = 0;
            while let Some(attrs) = at {
                if let Some(v) = keys.iter().find_map(|k| attrs.get(*k)) {
                    return Some(v);
                }
                hops += 1;
                at = attrs
                    .get("resolver")
                    .filter(|_| hops < 16)
                    .and_then(|r| self.styles.get(r))
                    .filter(|next| !std::ptr::eq(*next, attrs));
            }
        }
        self.styles
            .get("hvl-default")
            .and_then(|d| keys.iter().find_map(|k| d.get(*k)))
            .or_else(|| {
                self.styles
                    .get("default")
                    .and_then(|d| keys.iter().find_map(|k| d.get(*k)))
            })
    }

    fn style(&self, chain: &[&Attrs]) -> Style {
        let flag = |k: &[&str]| yes(self.find(k, chain));
        let family = self
            .find(&["family", "FontFamily"], chain)
            .map(|f| f.trim().to_owned())
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "Times New Roman".into());
        let size = self
            .find(&["size", "FontSize"], chain)
            .and_then(|s| s.trim().trim_start_matches('+').parse::<f32>().ok())
            .filter(|s| *s > 1.0 && *s < 400.0)
            .unwrap_or(12.0);
        Style {
            family,
            size,
            bold: flag(&["bold", "Bold"]),
            italic: flag(&["italic", "Italic"]),
            underline: flag(&["underline", "Underline"]),
            strike: flag(&["strikethrough", "StrikeThrough"]),
            color: self
                .find(&["foreground", "Foreground"], chain)
                .and_then(|c| color(c))
                .unwrap_or_else(|| "#000000".into()),
            background: self
                .find(&["background", "Background"], &chain[..chain.len().min(1)])
                .and_then(|c| color(c))
                .filter(|c| c != "#ffffff"),
        }
    }

    fn slice(&self, a: &Attrs) -> String {
        let num = |k: &str| a.get(k).and_then(|v| v.trim().parse::<usize>().ok());
        let (Some(from), Some(len)) = (num("startOffset"), num("length")) else {
            return String::new();
        };
        let to = from.saturating_add(len).min(self.text.len());
        let from = from.min(to);
        String::from_utf16_lossy(&self.text[from..to])
    }

    fn band(&mut self, n: roxmltree::Node) -> Band {
        let a = attrs_of(n);
        let mut blocks = Vec::new();
        for c in n.children().filter(|c| c.is_element()) {
            self.block(c, &mut blocks, Border::None);
        }
        let number = a
            .keys()
            .any(|k| k.starts_with("pageNumber-"))
            .then(|| self.page_number(&a));
        Band { blocks, number }
    }

    fn page_number(&self, a: &Attrs) -> PageNumber {
        let get = |k: &str| a.get(k).cloned().unwrap_or_default();
        let spec: u32 = get("pageNumber-spec")
            .trim_start_matches("BSP32_")
            .parse()
            .unwrap_or(0);
        let mut style = self.style(&[a]);
        if let Some(s) = a
            .get("pageNumber-fontSize")
            .and_then(|s| s.parse::<f32>().ok())
        {
            style.size = s;
        }
        if let Some(f) = a.get("pageNumber-fontFace").filter(|f| f.as_str() != "0") {
            style.family = f.clone();
        }
        style.bold = yes(a.get("pageNumber-fontBold"));
        style.italic = yes(a.get("pageNumber-fontItalic"));
        PageNumber {
            before: get("pageNumber-foreStr"),
            after: get("pageNumber-afterStr"),
            separator: a
                .get("pageNumber-separator")
                .or_else(|| a.get("pageNumber-seperator"))
                .cloned()
                .unwrap_or_else(|| "/".into()),
            start: get("pageNumber-pageStartNumStr")
                .trim()
                .parse()
                .unwrap_or(1),
            total: spec & 2048 != 0,
            align: if spec & 64 != 0 {
                Align::Right
            } else if spec & 32 != 0 {
                Align::Center
            } else {
                Align::Left
            },
            hide_first: spec & 4096 != 0,
            style,
        }
    }

    fn block(&mut self, n: roxmltree::Node, out: &mut Vec<Block>, border: Border) {
        match n.tag_name().name() {
            "paragraph" => out.push(Block::Para(self.para(n))),
            "table" => out.push(Block::Table(self.table(n, border))),
            "page-break" => out.push(Block::PageBreak),
            // Groupings: what they hold is laid out in their place.
            "section" | "imza" => {
                for c in n.children().filter(|c| c.is_element()) {
                    self.block(c, out, border);
                }
            }
            _ => {}
        }
    }

    fn para(&mut self, n: roxmltree::Node) -> Para {
        let pa = attrs_of(n);
        // Counted first: the list's number is the one thing a paragraph changes.
        let marker = self.marker(&pa);
        let num = |k: &str| {
            self.find(&[k], &[&pa])
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };
        let align = match self.find(&["Alignment"], &[&pa]).map(|v| v.trim()) {
            Some("1") => Align::Center,
            Some("2") => Align::Right,
            Some("3") => Align::Justify,
            _ => Align::Left,
        };
        let tabs = self
            .find(&["TabSet"], &[&pa])
            .map(|t| {
                t.split(',')
                    .filter_map(|s| s.split(':').next()?.trim().parse::<f32>().ok())
                    .filter(|p| *p > 0.0)
                    .collect()
            })
            .unwrap_or_default();
        let mut runs = Vec::new();
        for leaf in n.children().filter(|c| c.is_element()) {
            let la = attrs_of(leaf);
            match leaf.tag_name().name() {
                "content" | "space" | "field" => {
                    let text = self.slice(&la);
                    if !text.is_empty() {
                        runs.push(Run::Text(text, self.style(&[&la, &pa])));
                    }
                }
                "tab" => runs.push(Run::Tab(self.style(&[&la, &pa]))),
                "image" => {
                    if let Some(img) = image(&la) {
                        runs.push(img);
                    }
                }
                _ => {}
            }
        }
        // The paragraph's own end, `\n`, is no word; one inside is a line's end.
        if let Some(Run::Text(t, _)) = runs.last_mut() {
            while t.ends_with('\n') || t.ends_with('\r') {
                t.pop();
            }
        }
        let end = self.style(&[&pa]);
        Para {
            align,
            left: num("LeftIndent"),
            right: num("RightIndent"),
            first: num("FirstLineIndent") - num("Hanging"),
            above: num("SpaceAbove"),
            below: num("SpaceBelow"),
            spacing: num("LineSpacing").clamp(0.0, 4.0),
            tabs,
            marker,
            runs,
            end,
        }
    }

    fn marker(&mut self, pa: &Attrs) -> Option<String> {
        if yes(self.find(&["Bulleted"], &[pa])) {
            return Some("•".into());
        }
        if !yes(self.find(&["Numbered"], &[pa])) {
            return None;
        }
        let id = self.find(&["ListId"], &[pa]).cloned().unwrap_or_default();
        let level: i64 = self
            .find(&["ListLevel"], &[pa])
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let kind = self
            .find(&["NumberType"], &[pa])
            .cloned()
            .unwrap_or_else(|| "NUMBER_TYPE_NUMBER_DOT".into());
        let n = self.counters.entry((id, level)).or_insert(0);
        *n += 1;
        Some(numbered(*n, &kind))
    }

    fn table(&mut self, n: roxmltree::Node, outer: Border) -> Table {
        let ta = attrs_of(n);
        let border = border_of(&ta, outer);
        let rows = n
            .children()
            .filter(|c| c.tag_name().name() == "row")
            .map(|row| {
                let ra = attrs_of(row);
                let rb = border_of(&ra, border);
                let cells = row
                    .children()
                    .filter(|c| c.tag_name().name() == "cell")
                    .map(|cell| {
                        let ca = attrs_of(cell);
                        let cb = border_of(&ca, rb);
                        let pad = |k: &str| {
                            ca.get(k)
                                .and_then(|v| v.trim().parse::<f32>().ok())
                                .unwrap_or(2.0)
                        };
                        let mut blocks = Vec::new();
                        for c in cell.children().filter(|c| c.is_element()) {
                            self.block(c, &mut blocks, cb);
                        }
                        Cell {
                            blocks,
                            border: cb,
                            background: ca.get("background").and_then(|c| color(c)),
                            padding: [
                                pad("cellPaddingTop"),
                                pad("cellPaddingRight"),
                                pad("cellPaddingBottom"),
                                pad("cellPaddingLeft"),
                            ],
                        }
                    })
                    .collect();
                Row {
                    cells,
                    spans: spans_of(&ra),
                    border: rb,
                }
            })
            .collect();
        Table {
            rows,
            spans: spans_of(&ta),
        }
    }
}

/// `border`, inherited from above unless said here.
fn border_of(a: &Attrs, above: Border) -> Border {
    match a.get("border").map(|b| b.trim()) {
        None => above,
        Some("borderCell") => Border::Cell,
        Some("borderRow") => Border::Row,
        Some("borderTable") => Border::Table,
        Some(_) => Border::None,
    }
}

fn spans_of(a: &Attrs) -> Vec<f32> {
    a.get("columnSpans")
        .map(|s| {
            s.split(',')
                .filter_map(|v| v.trim().parse::<f32>().ok())
                .filter(|v| *v > 0.0)
                .collect()
        })
        .unwrap_or_default()
}

fn image(a: &Attrs) -> Option<Run> {
    let data = a.get("imageData")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.split_whitespace().collect::<String>())
        .ok()?;
    let (mime, natural) = if bytes.starts_with(b"\x89PNG") && bytes.len() > 24 {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        ("image/png", (w as f32, h as f32))
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        ("image/jpeg", jpeg_size(&bytes).unwrap_or((100.0, 100.0)))
    } else {
        return None;
    };
    let size = |k: &str, n: f32| {
        a.get(k)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| *v > 0.0)
            .map_or(n, f32::trunc)
    };
    Some(Run::Image {
        uri: format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ),
        width: size("width", natural.0).max(1.0),
        height: size("height", natural.1).max(1.0),
    })
}

/// A JPEG's size, from its first frame header.
fn jpeg_size(b: &[u8]) -> Option<(f32, f32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]);
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]);
            return Some((w as f32, h as f32));
        }
        i += 2 + len;
    }
    None
}

/// A list's number as its `NumberType` writes it.
fn numbered(n: i64, kind: &str) -> String {
    let body = if kind.contains("CHAR_BIG") {
        letters(n).to_uppercase()
    } else if kind.contains("CHAR_SMALL") {
        letters(n)
    } else if kind.contains("ROMAN_BIG") {
        roman(n)
    } else if kind.contains("ROMAN_SMALL") {
        roman(n).to_lowercase()
    } else {
        n.to_string()
    };
    if kind.ends_with("D_PARANTHESE") {
        format!("({body})")
    } else if kind.ends_with("PARANTHESE") {
        format!("{body})")
    } else if kind.ends_with("TRE") {
        format!("{body} -")
    } else {
        format!("{body}.")
    }
}

fn letters(mut n: i64) -> String {
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s.iter().rev().collect()
}

fn roman(mut n: i64) -> String {
    const R: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in R {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}
