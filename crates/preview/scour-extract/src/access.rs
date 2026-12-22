//! An Access database (`.mdb`, `.accdb`) as a book: a sheet per table, its
//! columns by name and its first rows, in the order they are stored. Read a
//! page at a time from the file — the catalogue, each table's definition, the
//! map of its pages and as many of those as its first rows need. Nothing is
//! written and no engine is linked; a database locked with a password is said
//! to be.

mod pages;
mod row;

use std::fs::File;

use scour_flow::{Block, Flow};

use crate::sqlite::{Value, sheet};
use pages::{Pages, u16_at, u32_at};

const ROWS: usize = 500;
const TABLES: usize = scour_flow::MOST_SHEETS;
/// The table of all objects is always here.
const CATALOGUE: u32 = 2;
const MOST_OBJECTS: usize = 20_000;
const MOST_COLUMNS: usize = 255;

struct Column {
    name: String,
    kind: u8,
    /// Its place in a row's map of what is not null.
    number: usize,
    /// Where it lies: among the fixed ones by bytes, or the others by turn.
    fixed: Option<usize>,
    turn: usize,
    len: usize,
    scale: u8,
}

struct Table {
    columns: Vec<Column>,
    /// Whether any column is of a length of its own.
    varies: bool,
    /// Where its map of pages is: a row, and the page it is on.
    map: u32,
}

/// The database `file`, as sheets.
pub(crate) fn database(file: File) -> Result<Flow, String> {
    let mut db = Pages::open(file)?;
    let mut blocks = Vec::new();
    for (name, page) in tables(&mut db)? {
        if blocks.len() >= TABLES {
            break;
        }
        let Some(table) = Table::read(&mut db, page) else {
            continue;
        };
        let rows = table.rows(&mut db, ROWS + 1);
        let columns: Vec<String> = table.columns.iter().map(|c| c.name.clone()).collect();
        blocks.push(Block::Sheet(sheet(&name, &columns, rows)));
    }
    if blocks.is_empty() {
        return Err("no tables".into());
    }
    Ok(Flow { blocks, cut: false }.bounded())
}

/// The tables somebody made, by name, each with its definition's page.
fn tables(db: &mut Pages) -> Result<Vec<(String, u32)>, String> {
    let all = Table::read(db, CATALOGUE).ok_or("locked with a password, or damaged")?;
    let place = |name: &str| all.columns.iter().position(|c| c.name == name);
    let (Some(id), Some(name), Some(kind), Some(flags)) =
        (place("Id"), place("Name"), place("Type"), place("Flags"))
    else {
        return Err("no catalogue in it".into());
    };
    let mut out: Vec<(String, u32)> = all
        .rows(db, MOST_OBJECTS)
        .into_iter()
        .filter_map(|r| match (&r[id], &r[name], &r[kind], &r[flags]) {
            // A table of its own, neither the program's nor hidden.
            (Value::Int(id), Value::Text(name), Value::Int(1), flags) => {
                let hidden = matches!(flags, Value::Int(f) if *f as u32 & 0x8000_000a != 0);
                let own = !hidden && !name.starts_with("MSys") && !name.starts_with('~');
                own.then(|| (name.clone(), *id as u32 & 0x00ff_ffff))
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|t| t.0.to_lowercase());
    Ok(out)
}

impl Table {
    /// The definition on `page`, and on those it runs on to.
    fn read(db: &mut Pages, page: u32) -> Option<Table> {
        let b = db.definition(page)?;
        let new = db.new;
        // Where the counts are, and how wide what follows them is.
        let (at, index, entry) = if new { (0x2b, 12, 25) } else { (0x17, 8, 18) };
        let varies = u16_at(&b, at)? > 0;
        let count = usize::from(u16_at(&b, at + 2)?).min(MOST_COLUMNS);
        let indexes = u32_at(&b, at + 8)? as usize;
        let map = u32_at(&b, at + 12)?;
        let first = (at + 20).checked_add(indexes.checked_mul(index)?)?;
        let mut names = first + count * entry;
        let mut columns = Vec::with_capacity(count);
        for n in 0..count {
            let c = b.get(first + n * entry..first + (n + 1) * entry)?;
            let (number, turn, flags, fixed, len) = if new {
                (
                    u16_at(c, 5)?,
                    u16_at(c, 7)?,
                    c[15],
                    u16_at(c, 21)?,
                    u16_at(c, 23)?,
                )
            } else {
                (
                    u16_at(c, 1)?,
                    u16_at(c, 3)?,
                    c[13],
                    u16_at(c, 14)?,
                    u16_at(c, 16)?,
                )
            };
            let (head, len_of) = if new {
                (2, usize::from(u16_at(&b, names)?))
            } else {
                (1, usize::from(*b.get(names)?))
            };
            let name = b.get(names + head..names + head + len_of)?;
            names += head + len_of;
            columns.push(Column {
                name: if new {
                    row::wide(name)
                } else {
                    crate::cp1254_decode(name)
                },
                kind: c[0],
                number: usize::from(number),
                fixed: (flags & 1 != 0).then_some(usize::from(fixed)),
                turn: usize::from(turn),
                len: usize::from(len),
                scale: if new { c[12] } else { c[10] },
            });
        }
        columns.sort_by_key(|c| c.number);
        Some(Table {
            columns,
            varies,
            map,
        })
    }

    /// Its first rows, `most` of them.
    fn rows(&self, db: &mut Pages, most: usize) -> Vec<Vec<Value>> {
        let mut out = Vec::new();
        for page in db.mapped(self.map) {
            let Some(rows) = db.rows_on(page) else {
                continue;
            };
            for place in rows {
                if out.len() >= most {
                    return out;
                }
                if let Some(bytes) = db.row(page, place)
                    && let Some(row) = self.values(&bytes, db)
                {
                    out.push(row);
                }
            }
            if db.spent() {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
