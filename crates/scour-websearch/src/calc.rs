//! A sum typed into the query, worked out: `+ - * / ^`, `×` and `÷` from a
//! phone's keyboard, brackets, `√` and `sqrt`, `pi`. A decimal is written with
//! a point or a comma; a number with both reads the last as the decimal.

/// The value of `query`, when it is a sum: two numbers and an operator at
/// least, nothing else, and not a date such as `2026-12-05` or `05/12/2026`.
pub fn evaluate(query: &str) -> Option<f64> {
    worked_out(query, false)
}

/// As [`evaluate`], and `%` read as a calculator reads it: `80+20%` is 96,
/// `80-20%` is 64, `80*20%` is 16. A percentage alone is not a sum.
pub fn evaluate_with_percent(query: &str) -> Option<f64> {
    worked_out(query, true)
}

fn worked_out(query: &str, percent: bool) -> Option<f64> {
    let text: String = query.chars().filter(|c| !c.is_whitespace()).collect();
    if text.is_empty() || a_date(&text) {
        return None;
    }
    let mut p = Parser {
        chars: text.chars().collect(),
        at: 0,
        operators: 0,
        numbers: 0,
        percent,
        marked: false,
        share: false,
    };
    let value = p.sum()?;
    let whole = p.at == p.chars.len();
    (whole && p.operators > 0 && p.numbers >= 1 && value.is_finite()).then_some(value)
}

/// `value` as the reader writes numbers: ten decimals at most, no trailing
/// zeros, a comma for the decimal when `comma`.
pub fn written(value: f64, comma: bool) -> String {
    let value = if value == 0.0 { 0.0 } else { value };
    let text = if value.abs() >= 1e15 || (value != 0.0 && value.abs() < 1e-9) {
        format!("{value:e}")
    } else {
        let fixed = format!("{value:.10}");
        let fixed = fixed.trim_end_matches('0').trim_end_matches('.');
        if fixed == "-0" {
            "0".to_owned()
        } else {
            fixed.to_owned()
        }
    };
    if comma { text.replace('.', ",") } else { text }
}

/// Digits cut by `-` twice or more, or by `/` or `.` exactly twice.
fn a_date(text: &str) -> bool {
    let only = |sep: char| text.chars().all(|c| c.is_ascii_digit() || c == sep);
    let cuts = |sep: char| text.matches(sep).count();
    (only('-') && cuts('-') >= 2) || (only('/') && cuts('/') == 2) || (only('.') && cuts('.') == 2)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    operators: u32,
    numbers: u32,
    /// `%` is read.
    percent: bool,
    /// The factor just read ended in `%`.
    marked: bool,
    /// The product just read was a percentage alone, a share of what it is
    /// added to or taken from.
    share: bool,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let yes = self.peek() == Some(c);
        self.at += usize::from(yes);
        yes
    }

    fn word(&mut self, w: &str) -> bool {
        let n = w.chars().count();
        let here: String = self
            .chars
            .iter()
            .skip(self.at)
            .take(n)
            .collect::<String>()
            .to_lowercase();
        let yes = here == w;
        if yes {
            self.at += n;
        }
        yes
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat('+') {
                self.operators += 1;
                let by = self.product()?;
                value += if self.share { value * by } else { by };
            } else if self.eat('-') || self.eat('−') {
                self.operators += 1;
                let by = self.product()?;
                value -= if self.share { value * by } else { by };
            } else {
                return Some(value);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        let mut alone = self.marked;
        loop {
            if self.eat('*') || self.eat('×') {
                self.operators += 1;
                alone = false;
                value *= self.unary()?;
            } else if self.eat('/') || self.eat('÷') {
                self.operators += 1;
                alone = false;
                let by = self.unary()?;
                if by == 0.0 {
                    return None;
                }
                value /= by;
            } else {
                self.share = alone;
                return Some(value);
            }
        }
    }

    /// A sign binds looser than a power: `-2^2` is −4.
    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') || self.eat('−') {
            return Some(-self.unary()?);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    /// A power leans right, and its exponent may carry a sign: `2^-1`.
    fn power(&mut self) -> Option<f64> {
        let base = self.root()?;
        let value = if self.eat('^') {
            self.operators += 1;
            base.powf(self.unary()?)
        } else {
            base
        };
        self.marked = self.percent && self.eat('%');
        Some(if self.marked { value / 100.0 } else { value })
    }

    fn root(&mut self) -> Option<f64> {
        if self.eat('√') || self.word("sqrt") {
            self.operators += 1;
            let of = self.root()?;
            return (of >= 0.0).then(|| of.sqrt());
        }
        self.atom()
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.sum()?;
            return self.eat(')').then_some(value);
        }
        if self.eat('π') || self.word("pi") {
            self.numbers += 1;
            return Some(std::f64::consts::PI);
        }
        self.number()
    }

    fn number(&mut self) -> Option<f64> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',')
        {
            self.at += 1;
        }
        let raw: String = self.chars[start..self.at].iter().collect();
        if !raw.chars().any(|c| c.is_ascii_digit()) {
            return None;
        }
        self.numbers += 1;
        plain(&raw)?.parse().ok()
    }
}

/// A number as Rust reads it: with both marks the last is the decimal and the
/// others group thousands; one mark once is the decimal, more than once groups.
fn plain(raw: &str) -> Option<String> {
    let Some(last) = raw.rfind(['.', ',']) else {
        return Some(raw.to_owned());
    };
    let both = raw.contains('.') && raw.contains(',');
    let mark = raw[last..].chars().next()?;
    if both || raw.matches(mark).count() == 1 {
        let (whole, part) = raw.split_at(last);
        let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
        if part[1..].contains(['.', ',']) {
            return None;
        }
        return Some(format!("{whole}.{}", &part[1..]));
    }
    Some(raw.chars().filter(char::is_ascii_digit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(q: &str) -> Option<String> {
        evaluate(q).map(|v| written(v, false))
    }

    #[test]
    fn sums_are_worked_out_as_they_are_read() {
        assert_eq!(is("2+2").as_deref(), Some("4"));
        assert_eq!(is("2 + 3 * 4").as_deref(), Some("14"));
        assert_eq!(is("(2+3)*4").as_deref(), Some("20"));
        assert_eq!(is("2^3^2").as_deref(), Some("512"), "a power leans right");
        assert_eq!(is("-2^2").as_deref(), Some("-4"));
        assert_eq!(is("2^-1").as_deref(), Some("0.5"));
        assert_eq!(is("12×3,5").as_deref(), Some("42"));
        assert_eq!(is("10÷4").as_deref(), Some("2.5"));
        assert_eq!(is("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(is("1.234,5*2").as_deref(), Some("2469"));
        assert_eq!(is("1,000,000/4").as_deref(), Some("250000"));
        assert_eq!(is("√16+1").as_deref(), Some("5"));
        assert_eq!(is("sqrt(2)^2").as_deref(), Some("2"));
        assert_eq!(is("2*pi").as_deref(), Some("6.2831853072"));
        assert_eq!(written(2.5, true), "2,5");
    }

    #[test]
    fn a_percentage_is_a_share_of_what_it_is_added_to() {
        let is = |q: &str| evaluate_with_percent(q).map(|v| written(v, false));
        assert_eq!(is("80+20%").as_deref(), Some("96"));
        assert_eq!(is("80 - 20 %").as_deref(), Some("64"));
        assert_eq!(is("80*20%").as_deref(), Some("16"));
        assert_eq!(is("20%×80").as_deref(), Some("16"));
        assert_eq!(is("200/50%").as_deref(), Some("400"));
        assert_eq!(is("2+2").as_deref(), Some("4"));
        assert_eq!(is("20%"), None);
        assert_eq!(is("5%3"), None);
        // Without it `%` is not a sum's, as before.
        assert_eq!(evaluate("80+20%"), None);
    }

    #[test]
    fn what_is_not_a_sum_is_left_to_the_search() {
        for q in [
            "2026",
            "-5",
            "rapor",
            "2026-12-05",
            "05/12/2026",
            "05.12.2026",
            "1/0",
            "2+",
            "(2+3",
            "√-1",
            "a+b",
            "2*x",
        ] {
            assert_eq!(evaluate(q), None, "{q}");
        }
    }
}
