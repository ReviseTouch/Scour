use super::*;

/// A `content.xml` of `text` and `elements`, A4 with the editor's margins.
fn xml(text: &str, elements: &str, footer: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<template format_id="1.7"><content><![CDATA[{text}]]></content><properties><pageFormat mediaSizeName="1" paperOrientation="1" leftMargin="70.875" rightMargin="70.875" topMargin="70.875" bottomMargin="70.875" headerFOffset="20.0" footerFOffset="20.0"/></properties><elements resolver="hvl-default">{footer}{elements}</elements><styles><style name="hvl-default" family="Times New Roman" size="12"/></styles></template>"#
    )
}

/// Paragraphs over `text`, one a line of it, each with `attrs`.
fn paras(text: &str, attrs: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let len = line.encode_utf16().count();
        out.push_str(&format!(
            r#"<paragraph {attrs}><content startOffset="{at}" length="{len}"/></paragraph>"#
        ));
        at += len;
    }
    out
}

fn lay(xml: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("d.udf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    zip.start_file("content.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut zip, xml.as_bytes()).unwrap();
    zip.finish().unwrap();
    let out = dir.path().join("pages");
    let n = run(&file, &out).expect("laid out");
    (1..=n)
        .map(|i| std::fs::read_to_string(out.join(format!("{i}.svg"))).unwrap())
        .collect()
}

#[test]
fn a_petition_is_laid_out_on_a4_with_its_title_its_table_and_its_words() {
    let title = "ANKARA ASLİYE HUKUK MAHKEMESİ SAYIN HAKİMLİĞİNE\n";
    let cells = ["DAVACI\n", "Deneme Kişi, Örnek Mah. No: 1\n"];
    let body = "Müvekkil ile davalı arasında yazılı kira sözleşmesi bulunmaktadır ve bu husus dosyaya sunulan belgelerle sabittir; kira bedeli her ayın beşinci gününe kadar ödenmektedir.\n";
    let text = format!("{title}{}{}{body}", cells[0], cells[1]);
    let t = title.encode_utf16().count();
    let c0 = cells[0].encode_utf16().count();
    let c1 = cells[1].encode_utf16().count();
    let b = body.encode_utf16().count();
    let elements = format!(
        r#"<paragraph Alignment="1" bold="true"><content startOffset="0" length="{t}"/></paragraph><table columnCount="2" columnSpans="120,330" border="borderCell"><row><cell><paragraph><content startOffset="{t}" length="{c0}"/></paragraph></cell><cell><paragraph><content startOffset="{}" length="{c1}"/></paragraph></cell></row></table><paragraph Alignment="3"><content startOffset="{}" length="{b}"/></paragraph>"#,
        t + c0,
        t + c0 + c1
    );
    let pages = lay(&xml(&text, &elements, ""));
    assert_eq!(pages.len(), 1);
    let p = &pages[0];
    assert!(p.starts_with("<svg") && p.contains(r#"width="595.3pt" height="841.9pt""#));
    assert!(p.contains("HAKİMLİĞİNE"), "the title, whole: {p}");
    assert!(p.contains(r#"font-weight="bold""#));
    // The table's cells, framed.
    assert!(p.matches("<line").count() >= 8);
    assert!(p.contains(">DAVACI<"));
    // Justified: the body's first line is set a word at a time.
    assert!(p.contains(">Müvekkil<"), "{p}");
}

#[test]
fn many_paragraphs_run_onto_pages_and_a_break_starts_one() {
    let line = "Bu husus dosyaya sunulan belgelerle de sabittir ve tekrar edilmiştir.\n";
    let text = line.repeat(120);
    let mut elements = paras(&text, r#"Alignment="0""#);
    // A page break after them, and one more line on its own page.
    let at = text.encode_utf16().count();
    let text = format!("{text}\nSON\n");
    elements.push_str(&format!(
        r#"<page-break><content startOffset="{at}" length="1"/></page-break><paragraph><content startOffset="{}" length="4"/></paragraph>"#,
        at + 1
    ));
    let pages = lay(&xml(&text, &elements, ""));
    assert!(pages.len() >= 3, "{} pages", pages.len());
    assert!(pages.last().unwrap().contains(">SON<"));
    assert!(!pages[0].contains(">SON<"));
}

#[test]
fn a_numbered_list_is_numbered_and_the_footer_counts_the_pages() {
    let text = "birinci madde\nikinci madde\n";
    let elements = paras(
        text,
        r#"Numbered="true" ListId="7" LeftIndent="18" FirstLineIndent="-18""#,
    );
    let footer =
        r#"<footer pageNumber-spec="BSP32_2088" pageNumber-foreStr="" pageNumber-separator="/"/>"#;
    let pages = lay(&xml(text, &elements, footer));
    let p = &pages[0];
    assert!(p.contains(">1.<") && p.contains(">2.<"), "{p}");
    assert!(p.contains(">1/1<"), "the page number: {p}");
}

#[test]
fn what_is_not_a_document_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.udf");
    std::fs::write(&file, "not xml at all").unwrap();
    assert!(run(&file, &dir.path().join("out")).is_err());
    assert!(!dir.path().join("out/1.svg").exists());
}
