//! A SQLite database's words for a content search: every row of every table,
//! one row a line — `table · column: value · column: value` — so a find is
//! shown with the table and the column it is in.

use super::{Db, Value, columns, rowid_alias};

/// Pages a database's tables may take, read from memory: a bound on a file
/// that loops, not on a large one.
const MOST_PAGES: usize = 1 << 22;

/// The words of the database in `bytes`, at most `cap` bytes of them.
pub fn words(bytes: Vec<u8>, cap: usize) -> Result<String, String> {
    from(Db::held(bytes)?, cap)
}

/// The same, read through `file` a page at a time: a database larger than
/// would be held in memory.
pub fn words_of_file(file: std::fs::File, cap: usize) -> Result<String, String> {
    from(Db::through(file)?, cap)
}

fn from(mut db: Db, cap: usize) -> Result<String, String> {
    let schema = db.rows(1, usize::MAX)?;
    let mut out = String::new();
    for (_, row) in schema {
        let [
            Value::Text(kind),
            Value::Text(name),
            _,
            Value::Int(root),
            sql,
            ..,
        ] = row.as_slice()
        else {
            continue;
        };
        let sql = match sql {
            Value::Text(s) => s.as_str(),
            _ => "",
        };
        // System tables, and tables without rowids, whose B-trees are an index's.
        if kind != "table"
            || name.starts_with("sqlite_")
            || *root <= 0
            || sql.to_ascii_uppercase().contains("WITHOUT ROWID")
        {
            continue;
        }
        let names = columns(sql);
        let alias = rowid_alias(sql);
        // A table that does not read — a page another writer was changing —
        // gives what it gave; the others are read all the same.
        let _ = db.each_row(*root as u32, MOST_PAGES, &mut |_, values| {
            line(&mut out, name, &names, alias, &values);
            out.len() < cap
        });
        if out.len() >= cap {
            break;
        }
    }
    Ok(out)
}

/// One row as a line: its values with words in them, each after its column.
pub(crate) fn line(
    out: &mut String,
    table: &str,
    names: &[String],
    alias: Option<usize>,
    values: &[Value],
) {
    let mut said = false;
    for (i, v) in values.iter().enumerate() {
        let text = match v {
            Value::Text(t) if !t.trim().is_empty() => {
                t.split_whitespace().collect::<Vec<_>>().join(" ")
            }
            Value::Int(n) if Some(i) != alias => n.to_string(),
            Value::Real(r) => r.to_string(),
            _ => continue,
        };
        if !said {
            out.push_str(table);
        }
        out.push_str(" · ");
        if let Some(column) = names.get(i) {
            out.push_str(column);
            out.push_str(": ");
        }
        out.push_str(&text);
        said = true;
    }
    if said {
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    /// A database the `sqlite3` program wrote; `None` where it is not installed.
    fn written(script: &str) -> Option<Vec<u8>> {
        let sqlite = std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("sqlite3"))
                .find(|p| p.is_file())
        })?;
        let path = std::env::temp_dir().join(format!("scour-words-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let ok = std::process::Command::new(sqlite)
            .arg(&path)
            .arg(script)
            .status()
            .is_ok_and(|s| s.success());
        let bytes = std::fs::read(&path).ok();
        let _ = std::fs::remove_file(&path);
        bytes.filter(|_| ok)
    }

    #[test]
    fn every_row_is_a_line_with_its_table_and_columns() {
        let long = "uzun ".repeat(3000);
        let Some(db) = written(&format!(
            "CREATE TABLE kisi (id INTEGER PRIMARY KEY, ad TEXT, puan REAL, foto BLOB);\
             INSERT INTO kisi VALUES (1, 'Ayşe  Yılmaz', 4.5, x'00ff'), (2, NULL, -3, NULL), (3, '{long}', 0, NULL);\
             CREATE TABLE sayi (x);\
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 2000) \
             INSERT INTO sayi SELECT i FROM n;"
        )) else {
            return;
        };
        let text = words(db, 1 << 20).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0], "kisi · ad: Ayşe Yılmaz · puan: 4.5",
            "the rowid and the blob left out"
        );
        assert_eq!(lines[1], "kisi · puan: -3");
        assert!(
            lines[2].starts_with("kisi · ad: uzun uzun") && lines[2].ends_with("uzun · puan: 0")
        );
        // Every row, past what a preview shows.
        assert_eq!(lines.len(), 3 + 2000);
        assert_eq!(lines[3 + 1999], "sayi · x: 2000");
    }
}
