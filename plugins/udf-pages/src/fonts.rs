//! The fonts a document names, found on this machine, and how wide a run of
//! text is in one. A family that is not here is stood in for by one drawn to
//! the same widths where there is one — Liberation for Times New Roman,
//! Arial and Courier New — so a line breaks where the editor broke it. The
//! SVG names the face found, so whoever draws it draws that one.

use std::collections::HashMap;

use crate::model::Style;

/// One face, its data kept and its widths learnt as they are asked.
struct Face {
    data: Vec<u8>,
    index: u32,
    /// What the SVG calls it.
    family: String,
    upem: f32,
    ascent: f32,
    descent: f32,
    gap: f32,
    widths: HashMap<char, f32>,
}

/// A face's measures at a size, in points.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
}

pub struct Fonts {
    db: fontdb::Database,
    faces: Vec<Face>,
    /// (asked family, bold, italic) → index into `faces`, or None.
    found: HashMap<(String, bool, bool), Option<usize>>,
}

/// Faces to try for a family, in order: itself, then those drawn to its widths.
fn stand_ins(family: &str) -> Vec<String> {
    let f = family.trim();
    let lower = f.to_lowercase();
    let serif = [
        "Times New Roman",
        "Liberation Serif",
        "Tinos",
        "Nimbus Roman",
        "DejaVu Serif",
        "Noto Serif",
    ];
    let sans = [
        "Arial",
        "Liberation Sans",
        "Arimo",
        "Helvetica",
        "DejaVu Sans",
        "Noto Sans",
    ];
    let mono = [
        "Courier New",
        "Liberation Mono",
        "Cousine",
        "DejaVu Sans Mono",
        "Noto Sans Mono",
    ];
    let mut out = vec![f.to_owned()];
    let rest: &[&str] = if lower.contains("courier") || lower.contains("mono") {
        &mono
    } else if lower == "calibri" {
        out.push("Carlito".into());
        &sans
    } else if lower == "cambria" {
        out.push("Caladea".into());
        &serif
    } else if [
        "arial",
        "helvetica",
        "verdana",
        "tahoma",
        "dialog",
        "0",
        "sansserif",
        "segoe ui",
    ]
    .iter()
    .any(|s| lower == *s)
    {
        &sans
    } else {
        &serif
    };
    out.extend(rest.iter().map(|s| (*s).to_owned()));
    out
}

impl Fonts {
    pub fn new() -> Fonts {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Fonts {
            db,
            faces: Vec::new(),
            found: HashMap::new(),
        }
    }

    fn face_of(&mut self, s: &Style) -> Option<usize> {
        let key = (s.family.clone(), s.bold, s.italic);
        if let Some(&f) = self.found.get(&key) {
            return f;
        }
        let names = stand_ins(&s.family);
        let id = names.iter().find_map(|name| {
            let families = [fontdb::Family::Name(name)];
            let q = fontdb::Query {
                families: &families,
                weight: if s.bold {
                    fontdb::Weight::BOLD
                } else {
                    fontdb::Weight::NORMAL
                },
                stretch: fontdb::Stretch::Normal,
                style: if s.italic {
                    fontdb::Style::Italic
                } else {
                    fontdb::Style::Normal
                },
            };
            self.db.query(&q)
        });
        let id = id.or_else(|| {
            let families = [fontdb::Family::Serif];
            self.db.query(&fontdb::Query {
                families: &families,
                ..Default::default()
            })
        });
        let face = id.and_then(|id| {
            let family = self.db.face(id)?.families.first()?.0.clone();
            let (data, index) = self.db.with_face_data(id, |d, i| (d.to_vec(), i))?;
            let parsed = ttf_parser::Face::parse(&data, index).ok()?;
            let upem = parsed.units_per_em() as f32;
            let (ascent, descent, gap) = (
                parsed.ascender() as f32 / upem,
                -(parsed.descender() as f32) / upem,
                parsed.line_gap() as f32 / upem,
            );
            Some(Face {
                data,
                index,
                family,
                upem,
                ascent,
                descent,
                gap,
                widths: HashMap::new(),
            })
        });
        let at = face.map(|f| {
            self.faces.push(f);
            self.faces.len() - 1
        });
        self.found.insert(key, at);
        at
    }

    /// The family the SVG names for `s`: the face found, else what was asked.
    pub fn family(&mut self, s: &Style) -> String {
        match self.face_of(s) {
            Some(i) => self.faces[i].family.clone(),
            None => s.family.clone(),
        }
    }

    pub fn metrics(&mut self, s: &Style) -> Metrics {
        match self.face_of(s) {
            Some(i) => {
                let f = &self.faces[i];
                Metrics {
                    ascent: f.ascent * s.size,
                    descent: f.descent * s.size,
                    gap: f.gap * s.size,
                }
            }
            None => Metrics {
                ascent: 0.89 * s.size,
                descent: 0.22 * s.size,
                gap: 0.04 * s.size,
            },
        }
    }

    /// How wide `text` is in `s`, in points.
    pub fn width(&mut self, text: &str, s: &Style) -> f32 {
        let Some(i) = self.face_of(s) else {
            return text.chars().count() as f32 * 0.5 * s.size;
        };
        let face = &mut self.faces[i];
        let missing: Vec<char> = text
            .chars()
            .filter(|c| !face.widths.contains_key(c))
            .collect();
        if !missing.is_empty()
            && let Ok(parsed) = ttf_parser::Face::parse(&face.data, face.index)
        {
            for c in missing {
                // Not in this face: the renderer falls back to another, of
                // about half an em.
                let w = parsed
                    .glyph_index(c)
                    .and_then(|g| parsed.glyph_hor_advance(g))
                    .map_or(0.5, |a| a as f32 / face.upem);
                face.widths.insert(c, w);
            }
        }
        text.chars()
            .map(|c| face.widths.get(&c).copied().unwrap_or(0.5))
            .sum::<f32>()
            * s.size
    }
}
