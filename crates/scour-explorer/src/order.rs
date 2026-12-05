//! The order of a pane: folders first, then by the chosen column; names in
//! the order a person counts, `img2` before `img10`.

use crate::Entry;
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    /// By extension, then name.
    Type,
}

/// Sorts in place; `descending` turns the column, never the folders-first rule.
pub fn order(entries: &mut [Entry], sort: Sort, descending: bool) {
    entries.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            let by = match sort {
                Sort::Name => natural(&a.name, &b.name),
                Sort::Size => a.size.cmp(&b.size).then_with(|| natural(&a.name, &b.name)),
                Sort::Modified => a
                    .modified
                    .cmp(&b.modified)
                    .then_with(|| natural(&a.name, &b.name)),
                Sort::Type => a
                    .ext()
                    .cmp(&b.ext())
                    .then_with(|| natural(&a.name, &b.name)),
            };
            if descending { by.reverse() } else { by }
        })
    });
}

/// Case set aside, and runs of digits compared as numbers.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (m, n) = (number(&mut a), number(&mut b));
                let by = m
                    .trim_start_matches('0')
                    .len()
                    .cmp(&n.trim_start_matches('0').len());
                let by = by.then_with(|| m.trim_start_matches('0').cmp(n.trim_start_matches('0')));
                if by != Ordering::Equal {
                    return by;
                }
            }
            (Some(x), Some(y)) => {
                let by = x.to_lowercase().cmp(y.to_lowercase());
                if by != Ordering::Equal {
                    return by;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.peek().copied().filter(char::is_ascii_digit) {
        digits.push(c);
        chars.next();
    }
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_count_as_numbers() {
        let mut names = vec!["img10.jpg", "IMG2.jpg", "img1.jpg", "a", "img02b"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a", "img1.jpg", "IMG2.jpg", "img02b", "img10.jpg"]);
    }
}
