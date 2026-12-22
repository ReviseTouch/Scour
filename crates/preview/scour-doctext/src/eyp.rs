//! A letter between Turkish offices as they send it (`.eyp`, an e-Yazışma
//! package): a zip of the letter, what is said of it in XML, its attachments
//! and signatures. What is said of it comes first, then the letter's words,
//! then the files. A name the package does not have is passed over, so one of
//! an older or a newer kind is shown as far as it is understood.

use std::io::{Cursor, Read as _};

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::facts::{Facts, listed, said};
use crate::program::title;
use crate::xmlflow::{El, Node, tree};

const MOST_PART: u64 = 32 << 20;
const MOST_WORDS: usize = 200_000;

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

pub(crate) fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let files: Vec<(String, u64)> = (0..zip.len())
        .filter_map(|n| {
            let file = zip.by_index_raw(n).ok()?;
            let name = file.name().ok()?.into_owned();
            (!file.is_dir()).then(|| (name, file.size()))
        })
        .collect();
    // What was said of it first, and what was once it was signed.
    let mut about: Vec<El> = files
        .iter()
        .filter(|(name, _)| base(name).to_lowercase().ends_with("ustveri.xml"))
        .filter_map(|(name, _)| tree(&part(&mut zip, name)?).ok())
        .collect();
    about.sort_by_key(|e| e.name != "Ustveri");
    let first = |name: &str| about.iter().find_map(|e| find(e, name));
    let text = |name: &str| first(name).map(El::text).unwrap_or_default();

    let mut out = Builder::default();
    title(
        &mut out,
        &text("Konu"),
        &said("Official letter (e-Yazışma)"),
    );
    let mut f = Facts::default();
    f.put("Number", text("BelgeNo"));
    f.put("Date", text("Tarih").replace('T', " "));
    f.put("From", first("Olusturan").map(who).unwrap_or_default());
    f.put("To", each(first("Dagitimlar"), "Dagitim", who));
    f.put("Secrecy", text("GuvenlikKodu"));
    f.put("References", each(first("Ilgiler"), "Ilgi", noted));
    f.put("Attachments", each(first("Ekler"), "Ek", noted));
    f.draw(&mut out);

    let letter = files.iter().find(|(name, _)| within(name, "UstYazi"));
    let words = letter.and_then(|(name, _)| words(&mut zip, name));
    if let Some(words) = words.filter(|w| !w.trim().is_empty()) {
        out.part("The letter");
        for line in words.lines().filter(|l| !l.trim().is_empty()) {
            out.words(line.trim(), false);
            out.flush();
        }
    }
    let rows: Vec<Vec<String>> = files
        .iter()
        .map(|(name, size)| vec![name.clone(), scour_extract::size(*size)])
        .collect();
    out.part("Contents");
    let aligns = vec![Align::Left, Align::Right];
    listed(&mut out, &["Name", "Size"], aligns, &rows);
    Ok(out.finish())
}

fn part(zip: &mut Zip<'_>, name: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let file = zip.by_name(name).ok()?;
    file.take(MOST_PART).read_to_end(&mut out).ok()?;
    Some(out)
}

/// The letter's words: it is a PDF.
fn words(zip: &mut Zip<'_>, name: &str) -> Option<String> {
    let bytes = part(zip, name)?;
    bytes
        .starts_with(b"%PDF")
        .then(|| crate::pdf::words(&bytes, MOST_WORDS).ok())?
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn within(path: &str, folder: &str) -> bool {
    path.trim_start_matches('/')
        .split_once('/')
        .is_some_and(|(top, _)| top.eq_ignore_ascii_case(folder))
}

fn kids(e: &El) -> impl Iterator<Item = &El> {
    e.kids.iter().filter_map(|k| match k {
        Node::El(e) => Some(e),
        Node::Text(_) => None,
    })
}

/// The first element of a name, the nearest to the top.
fn find<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    let mut row = vec![e];
    while !row.is_empty() {
        if let Some(found) = row.iter().find(|e| e.name == name) {
            return Some(found);
        }
        row = row.into_iter().flat_map(kids).collect();
    }
    None
}

/// An office's or a firm's name, or a person's.
fn who(e: &El) -> String {
    if let Some(name) = find(e, "Adi").or_else(|| find(e, "Ad")) {
        return name.text();
    }
    ["IlkAdi", "IkinciAdi", "Soyadi"]
        .into_iter()
        .filter_map(|n| find(e, n).map(El::text))
        .collect::<Vec<_>>()
        .join(" ")
}

/// An attachment or a letter this one answers, by what is said of it.
fn noted(e: &El) -> String {
    ["Etiket", "Tarih", "BelgeNo", "Ad", "Aciklama"]
        .into_iter()
        .filter_map(|n| find(e, n).map(El::text))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Each of a list's, a line each.
fn each(list: Option<&El>, name: &str, of: fn(&El) -> String) -> String {
    let lines: Vec<String> = list
        .into_iter()
        .flat_map(kids)
        .filter(|e| e.name == name)
        .map(of)
        .filter(|t| !t.is_empty())
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_letter_says_who_wrote_to_whom_and_of_what() {
        let first = r#"<Ustveri xmlns="urn:x"><Konu>Yıllık izin</Konu><GuvenlikKodu>TSD</GuvenlikKodu>
            <Dagitimlar><Dagitim><KurumKurulus><KKK>1</KKK><Adi>Bir Kurum</Adi></KurumKurulus></Dagitim>
            <Dagitim><GercekSahis><Kisi><IlkAdi>Ada</IlkAdi><Soyadi>Yılmaz</Soyadi></Kisi></GercekSahis></Dagitim></Dagitimlar>
            <Ekler><Ek><Id>7</Id><Ad>Çizelge</Ad></Ek></Ekler>
            <Olusturan><KurumKurulus><Adi>Öteki Kurum</Adi></KurumKurulus></Olusturan></Ustveri>"#;
        let last = "<NihaiUstveri><Tarih>2026-12-22T10:00:00</Tarih><BelgeNo>E-1-2</BelgeNo></NihaiUstveri>";
        let b = package(&[
            ("NihaiUstveri/NihaiUstveri.xml", last),
            ("Ustveri/Ustveri.xml", first),
            ("Ekler/cizelge.txt", "bir"),
        ]);
        let t = flow(&b).unwrap().bounded().text();
        assert!(
            t.starts_with(
                "Yıllık izin\nOfficial letter (e-Yazışma)\nNumber\nE-1-2\nDate\n2026-12-22 10:00:00"
            ),
            "{t}"
        );
        assert!(
            t.contains(
                "From\nÖteki Kurum\nTo\nBir Kurum\nAda Yılmaz\nSecrecy\nTSD\nAttachments\nÇizelge"
            ),
            "{t}"
        );
        assert!(t.contains("Ekler/cizelge.txt\n3 B"), "{t}");
    }

    #[test]
    fn one_that_says_nothing_of_itself_lists_its_files() {
        let t = flow(&package(&[("a.bin", "x")])).unwrap().bounded().text();
        assert!(t.contains("a.bin\n1 B"), "{t}");
        assert!(flow(b"PK\x03\x04").is_err());
    }
}
