//! OpenOffice.org 1's documents (`.sxw`, `.sxc`, `.sxi`): OpenDocument before
//! it was one, with the same prefixes. What was named otherwise is given
//! today's name as the tree is read, and the one reader reads both.

use super::{El, Node};

const OLD: &str = "http://openoffice.org/2000/office";

/// `root` with today's names, if it is of the old kind.
pub(super) fn renewed(mut root: El) -> El {
    let old = root
        .els()
        .any(|e| e.attr("xmlns:office").is_some_and(|ns| ns == OLD));
    if old {
        renew(&mut root, "", "text");
    }
    root
}

/// `class` is what the document is, a text or a sheet; `family` the kind of
/// style whose properties these are.
fn renew(el: &mut El, family: &str, class: &str) {
    let class = el.attr("office:class").unwrap_or(class).to_owned();
    let family = el.attr("style:family").unwrap_or(family).to_owned();
    for (name, value) in &mut el.attrs {
        match name.as_str() {
            "text:level" => *name = "text:outline-level".into(),
            "xlink:href" => {
                if let Some(inside) = value.strip_prefix('#')
                    && inside.starts_with("Pictures/")
                {
                    *value = inside.to_owned();
                }
            }
            _ => {
                if let Some(rest) = name.strip_prefix("table:")
                    && (rest == "value" || rest.ends_with("-value") || rest == "value-type")
                {
                    *name = format!("office:{rest}");
                }
            }
        }
    }
    if matches!(
        el.name.as_str(),
        "text:ordered-list" | "text:unordered-list"
    ) {
        el.name = "text:list".into();
    }
    let framed = el.name == "draw:frame";
    let mut kids = Vec::with_capacity(el.kids.len());
    for mut node in std::mem::take(&mut el.kids) {
        if let Node::El(kid) = &mut node {
            renew(kid, &family, &class);
            match kid.name.as_str() {
                "style:properties" => {
                    kids.extend(properties(kid, &family).map(Node::El));
                    continue;
                }
                // A picture and a box of text stood by themselves.
                "draw:image" | "draw:text-box" if !framed => {
                    let kid = std::mem::take(kid);
                    node = Node::El(El {
                        name: "draw:frame".into(),
                        attrs: kid.attrs.clone(),
                        kids: vec![Node::El(kid)],
                    });
                }
                _ => {}
            }
        }
        kids.push(node);
    }
    el.kids = kids;
    // The body holds what a document's own element holds now.
    if el.name == "office:body" {
        el.kids = vec![Node::El(El {
            name: format!("office:{class}"),
            attrs: Vec::new(),
            kids: std::mem::take(&mut el.kids),
        })];
    }
}

/// One bag of properties as the bags a style of this family has now.
fn properties(all: &El, family: &str) -> impl Iterator<Item = El> {
    let names: &[&str] = match family {
        "text" => &["text"],
        "paragraph" => &["paragraph", "text"],
        "table-cell" => &["table-cell", "paragraph", "text"],
        "table-column" => &["table-column"],
        "table-row" => &["table-row"],
        "table" => &["table"],
        "drawing-page" => &["drawing-page"],
        _ => &["graphic", "paragraph", "text"],
    };
    names.iter().map(move |name| El {
        name: format!("style:{name}-properties"),
        // Behind the words it is the paragraph's or the cell's, not theirs.
        attrs: all
            .attrs
            .iter()
            .filter(|(k, _)| k != "fo:background-color" || *name == names[0])
            .cloned()
            .collect(),
        kids: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::flow_flat;
    use scour_flow::Block;

    fn old(class: &str, styles: &str, body: &str) -> Vec<u8> {
        format!(
            r#"<office:document-content xmlns:office="{}" office:class="{class}"><office:automatic-styles>{styles}</office:automatic-styles><office:body>{body}</office:body></office:document-content>"#,
            super::OLD
        )
        .into_bytes()
    }

    #[test]
    fn an_old_text_keeps_its_headings_lists_and_letters() {
        let flow = flow_flat(&old(
            "text",
            r#"<style:style style:name="T1" style:family="text"><style:properties fo:font-weight="bold"/></style:style>"#,
            r#"<text:h text:level="1">Başlık</text:h><text:p>Bir <text:span text:style-name="T1">kalın</text:span> söz</text:p><text:unordered-list><text:list-item><text:p>madde</text:p></text:list-item></text:unordered-list>"#,
        ))
        .unwrap();
        let text = flow.text();
        assert!(
            text.starts_with("Başlık\nBir kalın söz\n") && text.contains("madde"),
            "{text}"
        );
        let Block::Para(p) = &flow.blocks[1] else {
            panic!()
        };
        assert!(p.runs.iter().any(|r| r.bold && r.text == "kalın"));
    }

    #[test]
    fn an_old_sheet_and_an_old_slide_are_theirs() {
        let sheet = flow_flat(&old(
            "spreadsheet",
            "",
            r#"<table:table table:name="Gelir"><table:table-row><table:table-cell table:value-type="float" table:value="7"><text:p>7,00</text:p></table:table-cell></table:table-row></table:table>"#,
        ))
        .unwrap();
        assert!(matches!(&sheet.blocks[0], Block::Sheet(s) if s.name == "Gelir"));
        let slide = flow_flat(&old(
            "presentation",
            "",
            r#"<draw:page draw:name="1"><draw:text-box svg:x="1inch" svg:y="1inch"><text:p>Sunu</text:p></draw:text-box></draw:page>"#,
        ))
        .unwrap();
        assert!(slide.text().contains("Sunu"));
    }
}
