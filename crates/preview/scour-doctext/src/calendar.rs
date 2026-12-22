//! A calendar (`.ics`) and a card of contacts (`.vcf`) as a flow. A
//! calendar's events and to-dos — when, where, how often, who — each a card
//! when there are few, a table when there are many. A contact as a card:
//! the picture it carries, its name, where it works, how to reach it. The
//! two are one text format, lines of `NAME;PARAM=…:value`, read once here.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::facts::{Facts, listed};

/// Events or contacts drawn each as a card; past these, a table.
const MOST_CARDS: usize = 12;
const MOST_ITEMS: usize = 50_000;

/// One property: its name, its parameters, its value as written.
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
    /// Its TYPE parameters, lowercase, however they are written.
    fn types(&self) -> Vec<String> {
        self.params
            .iter()
            .filter(|(k, v)| k.eq_ignore_ascii_case("type") || v.is_empty())
            .flat_map(|(k, v)| {
                let t = if v.is_empty() { k.as_str() } else { v.as_str() };
                t.split(',')
                    .map(|s| s.trim_matches('"').to_ascii_lowercase())
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

/// The components in order: each one's kind and its properties.
fn components(text: &str) -> Vec<(String, Vec<Prop>)> {
    let mut out: Vec<(String, Vec<Prop>)> = Vec::new();
    let mut stack: Vec<(String, Vec<Prop>)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        // vCard 2.1: a quoted-printable value goes on after a closing `=`.
        if let Some(last) = lines.last_mut()
            && last.ends_with('=')
            && last.to_ascii_uppercase().contains("QUOTED-PRINTABLE")
        {
            last.pop();
            last.push_str(line);
            continue;
        }
        lines.push(line.to_owned());
    }
    for line in lines {
        let Some(prop) = parse(&line) else { continue };
        match prop.name.as_str() {
            "BEGIN" => stack.push((prop.value.to_ascii_uppercase(), Vec::new())),
            "END" => {
                if let Some(c) = stack.pop()
                    && out.len() < MOST_ITEMS
                {
                    out.push(c);
                }
            }
            _ => {
                if let Some((_, props)) = stack.last_mut() {
                    props.push(prop);
                }
            }
        }
    }
    out
}

fn parse(line: &str) -> Option<Prop> {
    // The name and parameters end at the first colon outside quotes.
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some(i),
            _ => {}
        }
        None
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim();
    // A group's prefix, `item1.EMAIL`, is not the name.
    let name = name.rsplit('.').next()?.to_ascii_uppercase();
    let params = parts
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_ascii_uppercase(), v.to_owned()),
            None => (p.to_ascii_uppercase(), String::new()),
        })
        .collect::<Vec<_>>();
    let mut prop = Prop {
        name,
        params,
        value: value.to_owned(),
    };
    if prop
        .param("ENCODING")
        .is_some_and(|e| e.eq_ignore_ascii_case("QUOTED-PRINTABLE"))
        || prop.params.iter().any(|(k, _)| k == "QUOTED-PRINTABLE")
    {
        let bytes = quoted_printable(&prop.value);
        prop.value = match prop
            .param("CHARSET")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("windows-1254" | "iso-8859-9") => scour_extract::cp1254_decode(&bytes),
            Some("windows-1252" | "iso-8859-1") => bytes
                .iter()
                .map(|&b| scour_extract::cp1252_char(b))
                .collect(),
            _ => String::from_utf8_lossy(&bytes).into_owned(),
        };
    }
    Some(prop)
}

fn quoted_printable(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'='
            && let Some(h) = b.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(h).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// A text value's escapes undone: `\n`, `\,`, `\;`, `\\`.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn value(props: &[Prop], name: &str) -> Option<String> {
    props
        .iter()
        .find(|p| p.name == name)
        .map(|p| unescape(&p.value))
        .filter(|v| !v.trim().is_empty())
}

/// The calendar in `bytes`.
pub fn calendar(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes);
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("BEGIN:VCALENDAR")
    {
        return Err("not a calendar".into());
    }
    let all = components(&text);
    let cal_name = all
        .iter()
        .find(|(k, _)| k == "VCALENDAR")
        .and_then(|(_, p)| value(p, "X-WR-CALNAME"));
    let items: Vec<&(String, Vec<Prop>)> = all
        .iter()
        .filter(|(k, _)| matches!(k.as_str(), "VEVENT" | "VTODO" | "VJOURNAL"))
        .collect();
    let mut b = Builder::default();
    if let Some(n) = &cal_name {
        b.heading(2);
        b.words(n, false);
        b.end_heading();
    }
    let count = |k: &str| items.iter().filter(|(x, _)| x == k).count();
    let mut said = vec!["Calendar".to_owned()];
    for (k, one, many) in [
        ("VEVENT", "event", "events"),
        ("VTODO", "to-do", "to-dos"),
        ("VJOURNAL", "note", "notes"),
    ] {
        match count(k) {
            0 => {}
            1 => said.push(format!("1 {one}")),
            n => said.push(format!("{} {many}", scour_mesh::grouped(n))),
        }
    }
    b.caption(&said.join(" · "));
    let mut sorted = items.clone();
    sorted.sort_by_key(|(_, p)| {
        p.iter()
            .find(|x| x.name == "DTSTART")
            .and_then(|x| crate::facts::iso_seconds(&x.value))
            .unwrap_or(i64::MAX)
    });
    if sorted.len() <= MOST_CARDS {
        for (kind, props) in &sorted {
            b.heading(3);
            b.words(
                &value(props, "SUMMARY").unwrap_or_else(|| "(untitled)".into()),
                false,
            );
            b.end_heading();
            let mut f = Facts::default();
            if kind == "VTODO" {
                f.put("Kind", "to-do");
                f.put(
                    "Due",
                    props
                        .iter()
                        .find(|p| p.name == "DUE")
                        .map(when)
                        .unwrap_or_default(),
                );
            }
            f.put("When", span(props));
            f.put(
                "Repeats",
                props
                    .iter()
                    .find(|p| p.name == "RRULE")
                    .map(|p| repeats(&p.value))
                    .unwrap_or_default(),
            );
            f.put("Where", value(props, "LOCATION").unwrap_or_default());
            f.put(
                "Organiser",
                props
                    .iter()
                    .find(|p| p.name == "ORGANIZER")
                    .map(person)
                    .unwrap_or_default(),
            );
            let guests: Vec<String> = props
                .iter()
                .filter(|p| p.name == "ATTENDEE")
                .map(person)
                .collect();
            f.put("Guests", guests.join("\n"));
            f.put(
                "Status",
                value(props, "STATUS")
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default(),
            );
            f.put("Link", value(props, "URL").unwrap_or_default());
            f.draw(&mut b);
            if let Some(d) = value(props, "DESCRIPTION") {
                for para in d.split("\n\n").filter(|p| !p.trim().is_empty()) {
                    crate::facts::lines(&mut b, para.trim());
                    b.flush();
                }
            }
        }
    } else {
        let rows: Vec<Vec<String>> = sorted
            .iter()
            .map(|(_, p)| {
                vec![
                    p.iter()
                        .find(|x| x.name == "DTSTART")
                        .map(when)
                        .unwrap_or_default(),
                    value(p, "SUMMARY").unwrap_or_default(),
                    value(p, "LOCATION").unwrap_or_default(),
                    p.iter()
                        .find(|x| x.name == "RRULE")
                        .map(|x| repeats(&x.value))
                        .unwrap_or_default(),
                ]
            })
            .collect();
        listed(
            &mut b,
            &["When", "What", "Where", "Repeats"],
            vec![Align::Left; 4],
            &rows,
        );
    }
    Ok(b.finish())
}

/// A date or a time as written, `20240501T090000Z` or with its zone named.
fn when(p: &Prop) -> String {
    let (t, zone) = when_parts(p);
    format!("{t}{zone}")
}

/// The time, and what zone it is in: ` UTC`, ` (Europe/Istanbul)`, none.
fn when_parts(p: &Prop) -> (String, String) {
    let v = p.value.trim();
    let date_only = v.len() == 8
        || p.param("VALUE")
            .is_some_and(|x| x.eq_ignore_ascii_case("DATE"));
    let Some(secs) = crate::facts::iso_seconds(v) else {
        return (v.to_owned(), String::new());
    };
    let t = scour_extract::utc(secs);
    if date_only {
        return (t[..10].to_owned(), String::new());
    }
    let zone = if v.ends_with('Z') {
        " UTC".to_owned()
    } else if let Some(z) = p.param("TZID") {
        format!(" ({})", z.trim_matches('"'))
    } else {
        String::new()
    };
    (t, zone)
}

fn span(props: &[Prop]) -> String {
    let start = props.iter().find(|p| p.name == "DTSTART");
    let end = props.iter().find(|p| p.name == "DTEND");
    match (start, end) {
        (Some(s), Some(e)) => {
            let ((a, az), (b, bz)) = (when_parts(s), when_parts(e));
            // An all-day event ends the day after it does.
            if a.len() == 10 && b.len() == 10 {
                let last =
                    crate::facts::iso_seconds(&e.value).map(|x| scour_extract::utc(x - 86_400));
                match last {
                    Some(l) if l[..10] == a[..] => return format!("{a}, all day"),
                    Some(l) => return format!("{a} to {}, all day", &l[..10]),
                    None => {}
                }
            }
            if a.get(..10) == b.get(..10) && az == bz {
                format!("{a} to {}{bz}", b.get(11..).unwrap_or(&b))
            } else {
                format!("{a}{az} to {b}{bz}")
            }
        }
        (Some(s), None) => {
            let d = value(props, "DURATION").map(|d| {
                format!(
                    ", for {}",
                    d.to_lowercase().trim_start_matches('p').replace('t', "")
                )
            });
            format!("{}{}", when(s), d.unwrap_or_default())
        }
        _ => String::new(),
    }
}

/// A repeat rule as a sentence: `FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE`.
fn repeats(rule: &str) -> String {
    let get = |k: &str| {
        rule.split(';')
            .find_map(|p| p.split_once('=').filter(|(a, _)| a.eq_ignore_ascii_case(k)))
            .map(|(_, v)| v.to_owned())
    };
    let every: u32 = get("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1);
    let unit = match get("FREQ")
        .unwrap_or_default()
        .to_ascii_uppercase()
        .as_str()
    {
        "DAILY" => ("daily", "days"),
        "WEEKLY" => ("weekly", "weeks"),
        "MONTHLY" => ("monthly", "months"),
        "YEARLY" => ("yearly", "years"),
        "HOURLY" => ("hourly", "hours"),
        _ => return rule.to_owned(),
    };
    let mut out = if every > 1 {
        format!("every {every} {}", unit.1)
    } else {
        unit.0.to_owned()
    };
    if let Some(days) = get("BYDAY") {
        let days: Vec<String> = days.split(',').map(day).collect();
        out.push_str(&format!(" on {}", days.join(", ")));
    }
    if let Some(n) = get("COUNT") {
        out.push_str(&format!(", {n} times"));
    }
    if let Some(u) = get("UNTIL").and_then(|u| crate::facts::iso_seconds(&u)) {
        out.push_str(&format!(" until {}", &scour_extract::utc(u)[..10]));
    }
    out
}

/// A rule's day: `TH` as Thursday, `-1FR` as the last Friday of it.
fn day(code: &str) -> String {
    let code = code.trim();
    let (nth, d) = code.split_at(code.len().saturating_sub(2));
    let name = match d.to_ascii_uppercase().as_str() {
        "MO" => "Monday",
        "TU" => "Tuesday",
        "WE" => "Wednesday",
        "TH" => "Thursday",
        "FR" => "Friday",
        "SA" => "Saturday",
        "SU" => "Sunday",
        _ => return code.to_owned(),
    };
    let which = match nth.trim_start_matches('+').parse::<i32>() {
        Err(_) => return name.to_owned(),
        Ok(1) => "first",
        Ok(2) => "second",
        Ok(3) => "third",
        Ok(4) => "fourth",
        Ok(5) => "fifth",
        Ok(-1) => "last",
        Ok(-2) => "second to last",
        Ok(_) => return code.to_owned(),
    };
    format!("the {which} {name}")
}

/// An organiser or a guest: their name, else their address.
fn person(p: &Prop) -> String {
    let address = p
        .value
        .trim_start_matches("mailto:")
        .trim_start_matches("MAILTO:");
    match p.param("CN").map(|c| c.trim_matches('"')) {
        Some(name) if !name.is_empty() => format!("{name} <{address}>"),
        _ => address.to_owned(),
    }
}

/// The contacts in `bytes`.
pub fn contacts(bytes: &[u8]) -> Result<Flow, String> {
    let text = String::from_utf8_lossy(bytes);
    let cards: Vec<Vec<Prop>> = components(&text)
        .into_iter()
        .filter(|(k, _)| k == "VCARD")
        .map(|(_, p)| p)
        .collect();
    if cards.is_empty() {
        return Err("no contact in it".into());
    }
    let mut b = Builder::default();
    if cards.len() > 1 {
        b.caption(&format!("{} contacts", scour_mesh::grouped(cards.len())));
    }
    if cards.len() <= MOST_CARDS {
        for card in &cards {
            if let Some(photo) = photo(card) {
                b.picture(&photo, Some((7.0, 7.0)));
            }
            b.heading(if cards.len() > 1 { 3 } else { 2 });
            b.words(&name(card), false);
            b.end_heading();
            let work: Vec<String> = [
                value(card, "ORG").map(|o| o.replace(';', ", ").trim_end_matches(", ").to_owned()),
                value(card, "TITLE"),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !work.is_empty() {
                b.caption(&work.join(" · "));
            }
            let mut f = Facts::default();
            for p in card.iter().filter(|p| p.name == "TEL") {
                f.put(
                    &label("Phone", p),
                    p.value.trim_start_matches("tel:").to_owned(),
                );
            }
            for p in card.iter().filter(|p| p.name == "EMAIL") {
                f.put(&label("E-mail", p), p.value.clone());
            }
            for p in card.iter().filter(|p| p.name == "ADR") {
                let parts: Vec<String> = p
                    .value
                    .split(';')
                    .map(unescape)
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                f.put(&label("Address", p), parts.join(", "));
            }
            for p in card.iter().filter(|p| p.name == "URL") {
                f.put("Web", unescape(&p.value));
            }
            f.put("Birthday", value(card, "BDAY").unwrap_or_default());
            f.put("Nickname", value(card, "NICKNAME").unwrap_or_default());
            f.put("Note", value(card, "NOTE").unwrap_or_default());
            f.draw(&mut b);
        }
    } else {
        let rows: Vec<Vec<String>> = cards
            .iter()
            .map(|c| {
                vec![
                    name(c),
                    c.iter()
                        .find(|p| p.name == "TEL")
                        .map(|p| p.value.clone())
                        .unwrap_or_default(),
                    c.iter()
                        .find(|p| p.name == "EMAIL")
                        .map(|p| p.value.clone())
                        .unwrap_or_default(),
                    value(c, "ORG")
                        .map(|o| o.replace(';', ", "))
                        .unwrap_or_default(),
                ]
            })
            .collect();
        listed(
            &mut b,
            &["Name", "Phone", "E-mail", "Organisation"],
            vec![Align::Left; 4],
            &rows,
        );
    }
    Ok(b.finish())
}

fn name(card: &[Prop]) -> String {
    value(card, "FN")
        .or_else(|| {
            value(card, "N").map(|n| {
                let p: Vec<&str> = n.split(';').collect();
                [p.get(3), p.get(1), p.get(2), p.first(), p.get(4)]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        })
        .or_else(|| value(card, "ORG"))
        .unwrap_or_else(|| "(no name)".into())
}

/// `Phone`, or `Phone (mobile)`.
fn label(what: &str, p: &Prop) -> String {
    let kinds: Vec<&str> = p
        .types()
        .iter()
        .filter_map(|t| match t.as_str() {
            "cell" | "mobile" => Some("mobile"),
            "home" => Some("home"),
            "work" => Some("work"),
            "fax" => Some("fax"),
            _ => None,
        })
        .collect();
    if kinds.is_empty() {
        what.to_owned()
    } else {
        format!("{what} ({})", kinds.join(", "))
    }
}

/// The picture a card carries in itself: base64, in either vCard's way.
fn photo(card: &[Prop]) -> Option<Vec<u8>> {
    let p = card
        .iter()
        .find(|p| p.name == "PHOTO" || p.name == "LOGO")?;
    let v = p.value.trim();
    let data = if let Some(rest) = v.strip_prefix("data:") {
        rest.split_once(',')?.1
    } else if p
        .param("ENCODING")
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "b" | "base64"))
        || p.params.iter().any(|(k, _)| k == "BASE64")
    {
        v
    } else {
        return None;
    };
    let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    let padded = format!("{clean}{}", "=".repeat((4 - clean.len() % 4) % 4));
    scour_flow::decode(&padded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calendar_is_its_events_when_where_and_how_often() {
        let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Ev\r\nBEGIN:VEVENT\r\n\
SUMMARY:Haftalık toplantı\r\nDTSTART;TZID=Europe/Istanbul:20240501T090000\r\n\
DTEND;TZID=Europe/Istanbul:20240501T100000\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=WE;COUNT=5\r\n\
LOCATION:Oda 3\\, kat 2\r\nORGANIZER;CN=\"Ada Örnek\":mailto:ada@example.com\r\n\
DESCRIPTION:Gündem:\\nbir\\, iki \r\n uzun satır\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nSUMMARY:Bayram\r\nDTSTART;VALUE=DATE:20240410\r\nDTEND;VALUE=DATE:20240413\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";
        let t = calendar(ics.as_bytes()).unwrap().text();
        assert!(t.contains("Ev"), "{t}");
        assert!(t.contains("2 events"), "{t}");
        assert!(t.contains("Haftalık toplantı"), "{t}");
        assert!(
            t.contains("2024-05-01 09:00 to 10:00 (Europe/Istanbul)"),
            "{t}"
        );
        assert!(t.contains("every 2 weeks on Wednesday, 5 times"), "{t}");
        assert!(t.contains("Oda 3, kat 2"), "{t}");
        assert!(t.contains("Ada Örnek <ada@example.com>"), "{t}");
        assert!(t.contains("bir, iki uzun satır"), "{t}");
        assert!(t.contains("2024-04-10 to 2024-04-12, all day"), "{t}");
        // Ordered by when they start.
        assert!(t.find("Bayram") < t.find("Haftalık"), "{t}");
    }

    #[test]
    fn a_contact_is_its_name_and_how_to_reach_it() {
        let vcf = "BEGIN:VCARD\nVERSION:2.1\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=C3=96rnek;Ada;;;\n\
FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Ada =C3=96rnek\n\
TEL;CELL:+15550100\nEMAIL;HOME:ada@example.com\nORG:Example Ltd\nTITLE:Engineer\n\
ADR;WORK:;;1 Test Street;Springfield;;12345;Nowhere\nEND:VCARD\n\
BEGIN:VCARD\nVERSION:4.0\nFN:Bob Sample\nTEL;TYPE=work,voice:tel:+15550111\nEND:VCARD\n";
        let t = contacts(vcf.as_bytes()).unwrap().text();
        assert!(t.contains("2 contacts"), "{t}");
        assert!(t.contains("Ada Örnek"), "{t}");
        assert!(t.contains("Phone (mobile)"), "{t}");
        assert!(t.contains("+15550100"), "{t}");
        assert!(t.contains("E-mail (home)"), "{t}");
        assert!(t.contains("Example Ltd · Engineer"), "{t}");
        assert!(
            t.contains("1 Test Street, Springfield, 12345, Nowhere"),
            "{t}"
        );
        assert!(t.contains("Phone (work)"), "{t}");
    }

    #[test]
    fn what_is_neither_is_refused() {
        assert!(calendar(b"hello").is_err());
        assert!(contacts(b"##fileformat=VCFv4.2\n#CHROM\tPOS\n").is_err());
    }
}
