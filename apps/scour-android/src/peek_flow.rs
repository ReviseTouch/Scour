//! Rich document, e-book (EPUB), slide deck, and spreadsheet rendering in `Peek`
//! over the shared `FlowView` / `SheetView` Slint components (`scour-flow`).

use crate::ui::{FlowCell, FlowRow, GridCellView, GridRowView};
use crate::{Peek, Phone, model};
use i_slint_common::styled_text::{FormattedSpan, Style, StyledTextParagraph};
use scour_show::flow::{Align, Block, Flow, Locale, Marks, Para, Sheet};
use slint::private_unstable_api::re_exports::StyledText;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;
use std::time::Duration;

const FOUND_INK: u32 = 0xffd9_7706;
const FOUND_FILL: [u8; 3] = [0xff, 0xf0, 0xa6];
const GRID_EM: f32 = 12.0;

/// Multi-sheet workbook state kept on `Peeked` so sheet tabs switch cleanly.
pub(crate) struct FlowBook {
    sheets: Vec<Sheet>,
    locale: Locale,
    marks: Marks,
}

impl FlowBook {
    pub fn pick(&self, w: &Phone, index: usize) -> Vec<usize> {
        let Some(sheet) = self.sheets.get(index) else {
            return Vec::new();
        };
        let px: Vec<f32> = sheet.widths.iter().map(|c| c * GRID_EM).collect();
        let mut held = Vec::new();
        let mut rows: Vec<GridRowView> = Vec::with_capacity(sheet.rows.len());
        for (n, r) in sheet.rows.iter().enumerate() {
            let (row_cells, found) = grid_cells(r, &px, &self.locale, &self.marks);
            if found {
                held.push(n);
            }
            rows.push(GridRowView {
                cells: model(row_cells),
            });
        }
        let head = if sheet.frozen && !rows.is_empty() {
            held = held.into_iter().filter_map(|n| n.checked_sub(1)).collect();
            rows.remove(0).cells
        } else {
            ModelRc::default()
        };
        let p = w.global::<Peek>();
        p.set_flow_marks(model(shares(&held, rows.len())));
        p.set_flow_grid_width(px.iter().sum());
        p.set_flow_grid_head(head);
        p.set_flow_grid(model(rows));
        p.set_flow_sheet(i32::try_from(index).unwrap_or(0));
        if let Some(&first) = held.first() {
            goto_row(w, first);
        } else {
            p.set_flow_goto(-1);
        }
        held
    }
}

pub(crate) fn clear(p: &Peek) {
    p.set_flow_goto(-1);
    p.set_flow_book(false);
    p.set_flow_deck(false);
    p.set_flow_rows(ModelRc::default());
    p.set_flow_marks(ModelRc::default());
    p.set_flow_sheets(ModelRc::default());
    p.set_flow_grid(ModelRc::default());
    p.set_flow_grid_head(ModelRc::default());
}

/// Scrolls the active `FlowView` or `SheetView` to `row` once laid out.
pub(crate) fn goto_row(w: &Phone, row: usize) {
    let p = w.global::<Peek>();
    p.set_flow_goto(-1);
    let weak = w.as_weak();
    let turn = crate::peek::current_turn();
    slint::Timer::single_shot(Duration::from_millis(60), move || {
        if let Some(w) = weak.upgrade()
            && crate::peek::is_turn(turn)
        {
            w.global::<Peek>()
                .set_flow_goto(i32::try_from(row).unwrap_or(-1));
        }
    });
}

/// Populates `Peek` with `flow`, returning workbook state (if spreadsheet) and
/// row indices holding search hits.
pub(crate) fn show(
    w: &Phone,
    flow: Flow,
    terms: &[String],
    language: &str,
    turn: u64,
) -> (Option<FlowBook>, Vec<usize>) {
    let marks = Marks::new(terms);
    let sheets: Vec<Sheet> = flow.sheets().cloned().collect();
    let p = w.global::<Peek>();
    if !sheets.is_empty() {
        let names: Vec<slint::SharedString> =
            sheets.iter().map(|s| s.name.as_str().into()).collect();
        p.set_flow_sheets(model(names));
        p.set_flow_book(true);
        let book = FlowBook {
            sheets,
            locale: Locale::of(language),
            marks,
        };
        let held = book.pick(w, 0);
        return (Some(book), held);
    }

    p.set_flow_book(false);
    let mut pictures = Vec::new();
    let mut rows: Vec<FlowRow> = Vec::with_capacity(flow.blocks.len());
    let mut slides = 0usize;
    let deck = flow.blocks.iter().any(|b| matches!(b, Block::Slide(_)));
    let mut held = Vec::new();
    let mut check_find = |rows: &[FlowRow], at: usize, block: &Block| {
        if at < rows.len() && has_find(block, &marks) {
            held.push(at);
        }
    };
    for block in &flow.blocks {
        match block {
            Block::Slide(slide) => {
                slides += 1;
                let fill = color(slide.background.unwrap_or([0xff, 0xff, 0xff]));
                let ink = if slide.dark() {
                    slint::Color::from_rgb_u8(0xf6, 0xf8, 0xfa)
                } else {
                    slint::Color::from_rgb_u8(0x1f, 0x23, 0x28)
                };
                let card = |r: FlowRow| FlowRow {
                    carded: true,
                    card: fill,
                    ink,
                    ..r
                };
                rows.push(card(FlowRow {
                    kind: 4,
                    mark: slides.to_string().into(),
                    ..blank_row()
                }));
                for inner in &slide.blocks {
                    let at = rows.len();
                    note_picture(inner, at, &mut pictures);
                    rows.extend(rows_of(inner, &marks).into_iter().map(&card));
                    check_find(&rows, at, inner);
                }
                rows.push(card(FlowRow {
                    kind: 5,
                    ..blank_row()
                }));
            }
            _ => {
                let at = rows.len();
                note_picture(block, at, &mut pictures);
                rows.extend(rows_of(block, &marks));
                check_find(&rows, at, block);
            }
        }
    }
    p.set_flow_marks(model(shares(&held, rows.len())));
    let rows_model = Rc::new(VecModel::from(rows));
    p.set_flow_rows(ModelRc::from(rows_model));
    p.set_flow_deck(deck);
    if let Some(&first) = held.first() {
        goto_row(w, first);
    } else {
        p.set_flow_goto(-1);
    }
    if !pictures.is_empty() {
        decode_pictures(w, pictures, turn);
    }
    (None, held)
}

fn decode_pictures(w: &Phone, pictures: Vec<(usize, String)>, turn: u64) {
    let weak = w.as_weak();
    let _ = std::thread::Builder::new()
        .name("scour-flow-pic".into())
        .spawn(move || {
            for (row, data) in pictures {
                if !crate::peek::is_turn(turn) {
                    return;
                }
                let Some(buf) = decode_image(&data) else {
                    continue;
                };
                let weak_row = weak.clone();
                let _ = weak_row.upgrade_in_event_loop(move |w| {
                    if !crate::peek::is_turn(turn) {
                        return;
                    }
                    let model = w.global::<Peek>().get_flow_rows();
                    if let Some(mut r) = model.row_data(row) {
                        r.picture = slint::Image::from_rgba8(buf);
                        model.set_row_data(row, r);
                    }
                });
            }
        });
}

fn decode_image(data: &str) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let bytes = scour_show::flow::decode(data)?;
    let img = image::load_from_memory(&bytes).ok()?;
    let img = if img.width() > 1080 {
        img.resize(1080, 1080 * 4, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(slint::SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

fn note_picture(block: &Block, at: usize, pictures: &mut Vec<(usize, String)>) {
    if let Block::Picture(p) = block
        && scour_show::flow::PICTURE_TYPES.contains(&p.mime.as_str())
    {
        pictures.push((at, p.data.clone()));
    }
}

fn shares(rows: &[usize], total: usize) -> Vec<f32> {
    rows.iter()
        .map(|&n| (n as f32 + 0.5) / total.max(1) as f32)
        .collect()
}

fn has_find(block: &Block, m: &Marks) -> bool {
    match block {
        Block::Para(p) => !m.find(&p.text()).is_empty(),
        Block::Table(t) => t.rows.iter().any(|r| {
            r.cells
                .iter()
                .any(|c| c.paras.iter().any(|p| !m.find(&p.text()).is_empty()))
        }),
        _ => false,
    }
}

fn rows_of(block: &Block, marks: &Marks) -> Vec<FlowRow> {
    match block {
        Block::Para(p) => vec![FlowRow {
            kind: 0,
            text: styled(&[p], false, marks),
            size: p.size,
            align: align_id(p.align),
            indent: p.indent,
            before: p.before,
            after: p.after,
            mark: p.mark.as_str().into(),
            shade: color(p.shade.unwrap_or_default()),
            shaded: p.shade.is_some(),
            ..blank_row()
        }],
        Block::Table(t) => t
            .rows
            .iter()
            .enumerate()
            .map(|(n, r)| {
                let mut at = 0usize;
                let cells: Vec<FlowCell> = r
                    .cells
                    .iter()
                    .map(|c| {
                        let span = c.span.max(1) as usize;
                        let share: f32 = t.widths.iter().skip(at).take(span).sum();
                        at += span;
                        let paras: Vec<&Para> = c.paras.iter().collect();
                        FlowCell {
                            text: styled(&paras, r.head, marks),
                            share: if share > 0.0 {
                                share
                            } else {
                                1.0 / t.widths.len().max(1) as f32
                            },
                            shade: color(c.shade.unwrap_or_default()),
                            shaded: c.shade.is_some(),
                        }
                    })
                    .collect();
                FlowRow {
                    kind: 1,
                    cells: model(cells),
                    ruled: t.ruled,
                    last: n + 1 == t.rows.len(),
                    ..blank_row()
                }
            })
            .collect(),
        Block::Picture(p) => vec![FlowRow {
            kind: 2,
            pic_w: p.width,
            pic_h: p.height,
            ..blank_row()
        }],
        Block::Break => vec![FlowRow {
            kind: 3,
            ..blank_row()
        }],
        Block::Sheet(_) | Block::Slide(_) => Vec::new(),
    }
}

fn grid_cells(
    r: &scour_show::flow::GridRow,
    px: &[f32],
    locale: &Locale,
    marks: &Marks,
) -> (Vec<GridCellView>, bool) {
    let mut out = Vec::with_capacity(px.len());
    let mut at = 0usize;
    let mut found = false;
    for (i, c) in r.cells.iter().enumerate() {
        if at >= px.len() {
            break;
        }
        let span = (c.span.max(1) as usize).min(px.len() - at);
        let text = c.shown(locale);
        let width: f32 = px[at..at + span].iter().sum();
        let mut reach = width;
        if c.spills() {
            let mut col = at + span;
            for n in &r.cells[i + 1..] {
                if !n.blank() || col >= px.len() {
                    break;
                }
                let s = n.span.max(1) as usize;
                reach += px[col..(col + s).min(px.len())].iter().sum::<f32>();
                col += s;
            }
            if i + 1 >= r.cells.len() {
                reach += px[col.min(px.len())..].iter().sum::<f32>();
            }
        }
        let hit = !marks.find(&text).is_empty();
        found |= hit;
        out.push(GridCellView {
            text: text.lines().next().unwrap_or("").into(),
            width,
            reach,
            align: align_id(c.alignment()),
            bold: c.bold || hit,
            italic: c.italic,
            color: color(if hit {
                [0x1f, 0x23, 0x28]
            } else {
                c.color.unwrap_or_default()
            }),
            colored: c.color.is_some() || hit,
            shade: color(if hit {
                FOUND_FILL
            } else {
                c.shade.unwrap_or_default()
            }),
            shaded: c.shade.is_some() || hit,
        });
        at += span;
    }
    for &w in &px[at.min(px.len())..] {
        out.push(GridCellView {
            width: w,
            reach: w,
            ..GridCellView::default()
        });
    }
    (out, found)
}

fn align_id(a: Align) -> i32 {
    match a {
        Align::Left => 0,
        Align::Center => 1,
        Align::Right => 2,
    }
}

fn blank_row() -> FlowRow {
    FlowRow {
        size: 1.0,
        ..FlowRow::default()
    }
}

fn color(c: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(c[0], c[1], c[2])
}

fn styled(paras: &[&Para], bold: bool, marks: &Marks) -> StyledText {
    from_paragraphs(paras.iter().map(|p| paragraph(p, bold, marks)).collect())
}

fn from_paragraphs(paragraphs: slint::SharedVector<StyledTextParagraph>) -> StyledText {
    const _: () = assert!(
        std::mem::size_of::<StyledText>()
            == std::mem::size_of::<slint::SharedVector<StyledTextParagraph>>()
    );
    // SAFETY: `StyledText` is `#[repr(transparent)]` over `SharedVector<StyledTextParagraph>`
    // in the exact `=1.19.1` Slint release pinned across the workspace.
    unsafe { std::mem::transmute(paragraphs) }
}

fn paragraph(p: &Para, bold: bool, marks: &Marks) -> StyledTextParagraph {
    let mut text = String::new();
    let mut formatting = Vec::new();
    for r in &p.runs {
        let start = text.len();
        text.push_str(&r.text);
        let range = start..text.len();
        let mut style = |on: bool, style: Style| {
            if on && !range.is_empty() {
                formatting.push(FormattedSpan {
                    range: range.clone(),
                    style,
                });
            }
        };
        style(bold || r.bold || p.heading > 0, Style::Strong);
        style(r.italic, Style::Emphasis);
        style(r.underline, Style::Underline);
        style(r.strike, Style::Strikethrough);
        style(r.code, Style::Code);
        if let Some([red, green, blue]) = r.color {
            style(
                true,
                Style::Color(
                    0xff00_0000 | u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue),
                ),
            );
        }
        for (a, b) in marks.find(&r.text) {
            let found_range = start + a..start + b;
            for s in [Style::Color(FOUND_INK), Style::Strong, Style::Underline] {
                formatting.push(FormattedSpan {
                    range: found_range.clone(),
                    style: s,
                });
            }
        }
    }
    StyledTextParagraph {
        text,
        formatting,
        links: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_show::flow::Run;

    #[test]
    fn flow_paragraphs_convert_to_styled_rows_with_search_hits_marked() {
        let para = Para {
            runs: vec![Run {
                text: "Birinci Bölüm: Deniz".into(),
                bold: true,
                ..Run::default()
            }],
            heading: 1,
            size: 1.4,
            ..Para::default()
        };
        let marks = Marks::new(&["deniz".to_owned()]);
        let block = Block::Para(para);
        assert!(has_find(&block, &marks));
        let built = rows_of(&block, &marks);
        assert_eq!(built.len(), 1);
        assert_eq!(built[0].kind, 0);
        assert!((built[0].size - 1.4).abs() < 1e-5);
    }
}
