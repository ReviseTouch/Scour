//! Blocks laid out on pages: paragraphs broken into lines where the words
//! stop fitting, aligned as they say, justified but for their last line;
//! tables as rows of cells, a row kept whole on a page; the header and the
//! footer on every page, and the page's number where they ask for it.
//! Everything in points, from the page's top left.

use crate::fonts::Fonts;
use crate::model::{Align, Band, Block, Border, Doc, Para, Run, Style, Table};

/// One thing drawn.
#[derive(Debug, Clone)]
pub enum Op {
    /// `y` is the baseline.
    Text {
        x: f32,
        y: f32,
        text: String,
        family: String,
        style: Style,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uri: String,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: String,
    },
    Fill {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: String,
    },
}

impl Op {
    fn moved(mut self, dx: f32, dy: f32) -> Op {
        match &mut self {
            Op::Text { x, y, .. } | Op::Image { x, y, .. } | Op::Fill { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Op::Line { x1, y1, x2, y2, .. } => {
                *x1 += dx;
                *x2 += dx;
                *y1 += dy;
                *y2 += dy;
            }
        }
        self
    }
}

/// Something of a known height, its ops from its own top left.
#[derive(Debug, Clone, Default)]
struct Boxed {
    h: f32,
    ops: Vec<Op>,
}

pub struct Page {
    pub width: f32,
    pub height: f32,
    pub ops: Vec<Op>,
}

/// One piece of a paragraph, measured.
#[derive(Debug, Clone)]
enum Piece {
    Word(String, Style, f32),
    Space(String, Style, f32),
    Tab(Style),
    Image(String, f32, f32),
    Break,
}

/// A piece placed on a line, `x` from the paragraph's left.
#[derive(Debug, Clone)]
struct Placed {
    x: f32,
    piece: Piece,
}

fn pieces(runs: &[Run], fonts: &mut Fonts) -> Vec<Piece> {
    let mut out = Vec::new();
    for run in runs {
        match run {
            Run::Tab(s) => out.push(Piece::Tab(s.clone())),
            Run::Image { uri, width, height } => {
                out.push(Piece::Image(uri.clone(), *width, *height));
            }
            Run::Text(text, s) => {
                let mut word = String::new();
                let flush = |word: &mut String, out: &mut Vec<Piece>, fonts: &mut Fonts| {
                    if !word.is_empty() {
                        let w = fonts.width(word, s);
                        out.push(Piece::Word(std::mem::take(word), s.clone(), w));
                    }
                };
                for c in text.chars() {
                    match c {
                        '\n' | '\r' | '\u{2028}' => {
                            flush(&mut word, &mut out, fonts);
                            if c != '\r' {
                                out.push(Piece::Break);
                            }
                        }
                        '\t' => {
                            flush(&mut word, &mut out, fonts);
                            out.push(Piece::Tab(s.clone()));
                        }
                        // A no-break space binds its words.
                        ' ' => {
                            flush(&mut word, &mut out, fonts);
                            let w = fonts.width(" ", s);
                            out.push(Piece::Space(" ".into(), s.clone(), w));
                        }
                        // The placeholder an object stands on: drawn as nothing.
                        '\u{fffc}' => {}
                        c => word.push(c),
                    }
                }
                flush(&mut word, &mut out, fonts);
            }
        }
    }
    out
}

fn width_of(p: &Piece) -> f32 {
    match p {
        Piece::Word(_, _, w) | Piece::Space(_, _, w) => *w,
        Piece::Image(_, w, _) => *w,
        Piece::Tab(_) | Piece::Break => 0.0,
    }
}

/// The next tab stop after `x`, from the paragraph's stops, then every `every`.
fn next_tab(x: f32, stops: &[f32], every: f32) -> f32 {
    stops
        .iter()
        .copied()
        .filter(|s| *s > x + 0.01)
        .fold(None, |m: Option<f32>, s| Some(m.map_or(s, |m| m.min(s))))
        .unwrap_or_else(|| ((x + 0.01) / every).floor() * every + every)
}

/// A paragraph at `width`: its lines, each a box, and the space before and
/// after it.
fn para_lines(p: &Para, width: f32, tab: f32, fonts: &mut Fonts) -> (f32, Vec<Boxed>, f32) {
    let all = pieces(&p.runs, fonts);
    let right = (width - p.right).max(p.left + 12.0);
    let mut lines: Vec<(Vec<Placed>, bool)> = Vec::new();
    let mut line: Vec<Placed> = Vec::new();
    let first_x = p.left + p.first;
    let mut start = first_x;
    // The marker before the first line's words, hanging where it is put.
    let marker = p.marker.as_ref().map(|m| {
        let s = p
            .runs
            .iter()
            .find_map(|r| match r {
                Run::Text(_, s) | Run::Tab(s) => Some(s.clone()),
                Run::Image { .. } => None,
            })
            .unwrap_or_else(|| p.end.clone());
        let w = fonts.width(m, &s);
        let gap = fonts.width(" ", &s) * 2.0;
        start = (first_x + w + gap).max(p.left);
        Placed {
            x: first_x,
            piece: Piece::Word(m.clone(), s, w),
        }
    });
    if let Some(m) = marker {
        line.push(m);
    }
    let mut x = start;
    let mut i = 0;
    while i < all.len() {
        match &all[i] {
            Piece::Break => {
                lines.push((std::mem::take(&mut line), true));
                x = p.left;
                i += 1;
            }
            Piece::Space(..) => {
                line.push(Placed {
                    x,
                    piece: all[i].clone(),
                });
                x += width_of(&all[i]);
                i += 1;
            }
            Piece::Tab(s) => {
                let to = next_tab(x, &p.tabs, tab);
                if to > right && !line.is_empty() {
                    lines.push((std::mem::take(&mut line), false));
                    x = p.left;
                } else {
                    line.push(Placed {
                        x,
                        piece: Piece::Tab(s.clone()),
                    });
                    x = to;
                }
                i += 1;
            }
            Piece::Word(..) | Piece::Image(..) => {
                // A word goes whole: the run of pieces with no space between.
                let mut j = i;
                let mut w = 0.0;
                while j < all.len() && matches!(all[j], Piece::Word(..) | Piece::Image(..)) {
                    w += width_of(&all[j]);
                    j += 1;
                }
                let words_on_line = line
                    .iter()
                    .any(|q| matches!(q.piece, Piece::Word(..) | Piece::Image(..)));
                if x + w > right + 0.01 && words_on_line {
                    // The spaces it stopped at are not carried over.
                    while matches!(line.last().map(|q| &q.piece), Some(Piece::Space(..))) {
                        line.pop();
                    }
                    lines.push((std::mem::take(&mut line), false));
                    x = p.left;
                }
                for piece in &all[i..j] {
                    let pw = width_of(piece);
                    // Wider than a whole line: cut where it stops fitting.
                    if let Piece::Word(text, s, _) = piece
                        && x + pw > right + 0.01
                        && x <= p.left + 0.01
                    {
                        let mut part = String::new();
                        for c in text.chars() {
                            let mut next = part.clone();
                            next.push(c);
                            if x + fonts.width(&next, s) > right && !part.is_empty() {
                                let pw = fonts.width(&part, s);
                                line.push(Placed {
                                    x,
                                    piece: Piece::Word(std::mem::take(&mut part), s.clone(), pw),
                                });
                                lines.push((std::mem::take(&mut line), false));
                                x = p.left;
                                part.push(c);
                            } else {
                                part = next;
                            }
                        }
                        let pw = fonts.width(&part, s);
                        line.push(Placed {
                            x,
                            piece: Piece::Word(part, s.clone(), pw),
                        });
                        x += pw;
                        continue;
                    }
                    line.push(Placed {
                        x,
                        piece: piece.clone(),
                    });
                    x += pw;
                }
                i = j;
            }
        }
    }
    lines.push((line, true));

    let boxes = lines
        .into_iter()
        .map(|(mut line, last)| {
            while matches!(line.last().map(|q| &q.piece), Some(Piece::Space(..))) {
                line.pop();
            }
            line_box(p, line, last, right, fonts)
        })
        .collect();
    (p.above.max(0.0), boxes, p.below.max(0.0))
}

/// One line, aligned, as ops from its top left.
fn line_box(p: &Para, mut line: Vec<Placed>, last: bool, right: f32, fonts: &mut Fonts) -> Boxed {
    // Height: the tallest of what stands on it, or the paragraph's own font.
    let (mut asc, mut desc) = (0.0f32, 0.0f32);
    let mut lead = 0.0f32;
    for q in &line {
        match &q.piece {
            Piece::Word(_, s, _) | Piece::Space(_, s, _) | Piece::Tab(s) => {
                let m = fonts.metrics(s);
                asc = asc.max(m.ascent);
                desc = desc.max(m.descent);
                lead = lead.max(m.gap);
            }
            Piece::Image(_, _, h) => asc = asc.max(*h),
            Piece::Break => {}
        }
    }
    if asc == 0.0 {
        let m = fonts.metrics(&p.end);
        (asc, desc, lead) = (m.ascent, m.descent, m.gap);
    }
    let h = (asc + desc + lead) * (1.0 + p.spacing);

    // Where it starts and how much is left: a line after a tab is aligned
    // from that tab, as the editor keeps a tabbed column where it is.
    let from = line
        .iter()
        .rposition(|q| matches!(q.piece, Piece::Tab(_)))
        .map_or(0, |t| t + 1);
    let end = line.last().map_or(0.0, |q| q.x + width_of(&q.piece));
    let free = (right - end).max(0.0);
    match p.align {
        Align::Center | Align::Right => {
            let shift = if p.align == Align::Center {
                free / 2.0
            } else {
                free
            };
            for q in &mut line[from..] {
                q.x += shift;
            }
        }
        Align::Justify if !last => {
            let gaps: Vec<usize> = (from..line.len())
                .filter(|&k| matches!(line[k].piece, Piece::Space(..)) && k > from)
                .collect();
            if !gaps.is_empty() && free > 0.0 {
                let each = free / gaps.len() as f32;
                let mut add = 0.0;
                for (k, q) in line.iter_mut().enumerate().skip(from) {
                    if gaps.contains(&k) {
                        add += each;
                    }
                    q.x += add;
                }
            }
        }
        _ => {}
    }

    let base = asc + lead / 2.0;
    let mut ops = Vec::new();
    // Words in one style that stand together are one text: fewer elements,
    // and the renderer's own spacing between them is the font's.
    let mut run: Option<(f32, String, Style, f32)> = None;
    let flush =
        |run: &mut Option<(f32, String, Style, f32)>, ops: &mut Vec<Op>, fonts: &mut Fonts| {
            if let Some((x, text, style, w)) = run.take() {
                decorate(&mut *ops, x, base, w, &style, fonts);
                let family = fonts.family(&style);
                ops.push(Op::Text {
                    x,
                    y: base,
                    text,
                    family,
                    style,
                });
            }
        };
    let justified = p.align == Align::Justify && !last;
    for q in line {
        match q.piece {
            Piece::Word(text, s, w) | Piece::Space(text, s, w) => {
                let joins = run.as_ref().is_some_and(|(x, _, rs, rw)| {
                    *rs == s && (x + rw - q.x).abs() < 0.05 && !(justified && text == " ")
                });
                if joins {
                    if let Some((_, t, _, rw)) = run.as_mut() {
                        t.push_str(&text);
                        *rw += w;
                    }
                } else {
                    flush(&mut run, &mut ops, fonts);
                    if !(justified && text == " ") {
                        run = Some((q.x, text, s, w));
                    }
                }
            }
            Piece::Image(uri, w, ih) => {
                flush(&mut run, &mut ops, fonts);
                ops.push(Op::Image {
                    x: q.x,
                    y: base - ih,
                    w,
                    h: ih,
                    uri,
                });
            }
            Piece::Tab(_) | Piece::Break => flush(&mut run, &mut ops, fonts),
        }
    }
    flush(&mut run, &mut ops, fonts);
    Boxed { h, ops }
}

/// A run's fill behind it and its lines through and under it.
fn decorate(ops: &mut Vec<Op>, x: f32, base: f32, w: f32, s: &Style, fonts: &mut Fonts) {
    if let Some(bg) = &s.background {
        let m = fonts.metrics(s);
        ops.push(Op::Fill {
            x,
            y: base - m.ascent,
            w,
            h: m.ascent + m.descent,
            color: bg.clone(),
        });
    }
    let line = |y: f32| Op::Line {
        x1: x,
        y1: y,
        x2: x + w,
        y2: y,
        width: (s.size / 16.0).max(0.5),
        color: s.color.clone(),
    };
    if s.underline {
        ops.push(line(base + s.size * 0.12));
    }
    if s.strike {
        ops.push(line(base - s.size * 0.3));
    }
}

/// The rows of a table at `width`, each whole.
fn table_rows(t: &Table, width: f32, tab: f32, fonts: &mut Fonts) -> Vec<Boxed> {
    let count = t.rows.len();
    t.rows
        .iter()
        .enumerate()
        .map(|(ri, row)| {
            let n = row.cells.len().max(1);
            let spans = if row.spans.len() == n {
                &row.spans
            } else {
                &t.spans
            };
            let widths: Vec<f32> = if spans.len() == n {
                let sum: f32 = spans.iter().sum();
                spans.iter().map(|s| width * s / sum.max(0.01)).collect()
            } else {
                vec![width / n as f32; n]
            };
            let mut cells = Vec::new();
            let mut h: f32 = 2.0;
            let mut x = 0.0;
            for (cell, &cw) in row.cells.iter().zip(&widths) {
                let [pt, pr, pb, pl] = cell.padding;
                let inner = stack(&cell.blocks, (cw - pl - pr).max(4.0), tab, fonts);
                h = h.max(inner.h + pt + pb);
                cells.push((x, cw, inner, cell));
                x += cw;
            }
            let mut ops = Vec::new();
            for (x, cw, inner, cell) in cells {
                if let Some(bg) = &cell.background {
                    ops.push(Op::Fill {
                        x,
                        y: 0.0,
                        w: cw,
                        h,
                        color: bg.clone(),
                    });
                }
                let [pt, _, _, pl] = cell.padding;
                ops.extend(inner.ops.into_iter().map(|o| o.moved(x + pl, pt)));
                if cell.border == Border::Cell {
                    rect(&mut ops, x, 0.0, cw, h);
                }
            }
            match row.border {
                Border::Row => rect(&mut ops, 0.0, 0.0, width, h),
                Border::Table => {
                    let mut edge = |x1, y1, x2, y2| ops.push(hair(x1, y1, x2, y2));
                    edge(0.0, 0.0, 0.0, h);
                    edge(width, 0.0, width, h);
                    if ri == 0 {
                        edge(0.0, 0.0, width, 0.0);
                    }
                    if ri + 1 == count {
                        edge(0.0, h, width, h);
                    }
                }
                _ => {}
            }
            Boxed { h, ops }
        })
        .collect()
}

fn hair(x1: f32, y1: f32, x2: f32, y2: f32) -> Op {
    Op::Line {
        x1,
        y1,
        x2,
        y2,
        width: 0.5,
        color: "#000000".into(),
    }
}

fn rect(ops: &mut Vec<Op>, x: f32, y: f32, w: f32, h: f32) {
    ops.push(hair(x, y, x + w, y));
    ops.push(hair(x + w, y, x + w, y + h));
    ops.push(hair(x, y + h, x + w, y + h));
    ops.push(hair(x, y, x, y + h));
}

/// Blocks one under another, with no pages: a cell's, a header's.
fn stack(blocks: &[Block], width: f32, tab: f32, fonts: &mut Fonts) -> Boxed {
    let mut out = Boxed::default();
    for item in flow_items(blocks, width, tab, fonts) {
        if let Item::Box(b) = item {
            out.ops
                .extend(b.ops.into_iter().map(|o| o.moved(0.0, out.h)));
            out.h += b.h;
        }
    }
    out
}

/// What flows down a page: boxes, the gaps between paragraphs, and breaks.
enum Item {
    Box(Boxed),
    Gap(f32),
    Break,
}

fn flow_items(blocks: &[Block], width: f32, tab: f32, fonts: &mut Fonts) -> Vec<Item> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Para(p) => {
                let (above, lines, below) = para_lines(p, width, tab, fonts);
                if above > 0.0 {
                    out.push(Item::Gap(above));
                }
                out.extend(lines.into_iter().map(Item::Box));
                if below > 0.0 {
                    out.push(Item::Gap(below));
                }
            }
            Block::Table(t) => {
                out.extend(table_rows(t, width, tab, fonts).into_iter().map(Item::Box))
            }
            Block::PageBreak => out.push(Item::Break),
        }
    }
    out
}

/// The document's pages.
pub fn pages(doc: &Doc, fonts: &mut Fonts) -> Vec<Page> {
    let pg = doc.page;
    let width = (pg.width - pg.left - pg.right).max(36.0);
    let header = stack(&doc.header.blocks, width, pg.tab, fonts);
    let footer = stack(&doc.footer.blocks, width, pg.tab, fonts);
    let top = pg.top.max(if header.h > 0.0 {
        pg.header_offset + header.h
    } else {
        0.0
    });
    let footer_y = pg.height - pg.footer_offset - footer.h;
    let bottom = (pg.height - pg.bottom).min(if footer.h > 0.0 { footer_y } else { f32::MAX });
    let bottom = bottom.max(top + 36.0);

    let mut pages: Vec<Vec<Op>> = vec![Vec::new()];
    let mut y = top;
    for item in flow_items(&doc.body, width, pg.tab, fonts) {
        match item {
            Item::Break => {
                pages.push(Vec::new());
                y = top;
            }
            // A gap at a page's top is not kept.
            Item::Gap(g) => {
                if y > top {
                    y += g;
                }
            }
            Item::Box(b) => {
                if y + b.h > bottom + 0.01 && y > top + 0.01 {
                    pages.push(Vec::new());
                    y = top;
                }
                let page = pages.last_mut().expect("a page");
                page.extend(b.ops.into_iter().map(|o| o.moved(pg.left, y)));
                y += b.h;
            }
        }
    }
    // An empty last page left by a closing break is not a page.
    if pages.len() > 1 && pages.last().is_some_and(Vec::is_empty) {
        pages.pop();
    }

    let total = pages.len();
    pages
        .into_iter()
        .enumerate()
        .map(|(i, mut ops)| {
            ops.extend(
                header
                    .ops
                    .iter()
                    .cloned()
                    .map(|o| o.moved(pg.left, pg.header_offset)),
            );
            ops.extend(
                footer
                    .ops
                    .iter()
                    .cloned()
                    .map(|o| o.moved(pg.left, footer_y)),
            );
            for (band, at_top) in [(&doc.header, true), (&doc.footer, false)] {
                if let Some(op) = number(band, i, total, at_top, &pg, width, fonts) {
                    ops.push(op);
                }
            }
            Page {
                width: pg.width,
                height: pg.height,
                ops,
            }
        })
        .collect()
}

/// The page number a band writes, placed in it.
fn number(
    band: &Band,
    i: usize,
    total: usize,
    at_top: bool,
    pg: &crate::model::PageSetup,
    width: f32,
    fonts: &mut Fonts,
) -> Option<Op> {
    let n = band.number.as_ref()?;
    if n.hide_first && i == 0 {
        return None;
    }
    let mut text = format!("{}{}", n.before, n.start + i as i64);
    if n.total {
        text.push_str(&format!("{}{}", n.separator, total as i64 + n.start - 1));
    }
    text.push_str(&n.after);
    let w = fonts.width(&text, &n.style);
    let m = fonts.metrics(&n.style);
    let x = pg.left
        + match n.align {
            Align::Center => (width - w) / 2.0,
            Align::Right => width - w,
            _ => 0.0,
        };
    let y = if at_top {
        pg.header_offset + m.ascent
    } else {
        pg.height - pg.footer_offset - m.descent
    };
    Some(Op::Text {
        x,
        y,
        text,
        family: fonts.family(&n.style),
        style: n.style.clone(),
    })
}
