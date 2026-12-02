//! Arbitrary chapter HTML -> well-formed XHTML limited to text tags (no attributes, scripts or images).

use super::html::{tokenize, Token, VOID};

const KEEP: [&str; 28] = [
    "p",
    "em",
    "i",
    "strong",
    "b",
    "u",
    "s",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "ul",
    "ol",
    "li",
    "sup",
    "sub",
    "small",
    "table",
    "tr",
    "td",
    "th",
    "tbody",
    "thead",
    "br",
    "hr",
];
/// Containers turned into paragraphs.
const BLOCKS: [&str; 4] = ["div", "section", "article", "center"];
/// Dropped together with their content.
const DROP: [&str; 12] = [
    "script", "style", "iframe", "noscript", "svg", "form", "button", "input", "select", "nav",
    "footer", "header",
];

/// Escapes text for XML; also removes characters XML 1.0 forbids.
pub fn xml_escape(s: &str) -> String {
    let ok: String = s
        .chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r') || (*c >= ' ' && *c != '\u{fffe}' && *c != '\u{ffff}')
        })
        .collect();
    quick_xml::escape::escape(ok).into_owned()
}

pub fn sanitize(html: &str) -> String {
    let mut out = String::new();
    let mut open: Vec<&'static str> = Vec::new();
    let mut dropping: Vec<String> = Vec::new();
    for t in tokenize(html) {
        match t {
            Token::Start { tag, .. } => {
                if DROP.contains(&tag.as_str()) {
                    if !VOID.contains(&tag.as_str()) {
                        dropping.push(tag); // void elements (input) have no end tag to wait for
                    }
                    continue;
                }
                if !dropping.is_empty() {
                    continue;
                }
                let tag = if BLOCKS.contains(&tag.as_str()) {
                    "p".to_string()
                } else {
                    tag
                };
                let Some(known) = KEEP.iter().find(|k| **k == tag) else {
                    continue;
                };
                if *known == "br" || *known == "hr" {
                    out.push_str(&format!("<{known}/>"));
                    continue;
                }
                if *known == "p" && open.contains(&"p") {
                    close(&mut out, &mut open, "p"); // no nested <p>
                }
                out.push_str(&format!("<{known}>"));
                open.push(known);
            }
            Token::End(tag) => {
                if let Some(pos) = dropping.iter().rposition(|d| *d == tag) {
                    dropping.truncate(pos);
                } else if dropping.is_empty() {
                    let tag = if BLOCKS.contains(&tag.as_str()) {
                        "p"
                    } else {
                        tag.as_str()
                    };
                    close(&mut out, &mut open, tag);
                }
            }
            Token::Text(s) if dropping.is_empty() => out.push_str(&xml_escape(&s)),
            Token::Text(_) => {}
        }
    }
    while let Some(t) = open.pop() {
        out.push_str(&format!("</{t}>"));
    }
    remove_empty_paragraphs(&out)
}

/// Closes `tag` (and whatever is open above it); ignored when `tag` is not open.
fn close(out: &mut String, open: &mut Vec<&'static str>, tag: &str) {
    if !open.contains(&tag) {
        return;
    }
    while let Some(t) = open.pop() {
        out.push_str(&format!("</{t}>"));
        if t == tag {
            break;
        }
    }
}

fn remove_empty_paragraphs(s: &str) -> String {
    let mut s = s.to_string();
    loop {
        let before = s.len();
        s = s.replace("<p></p>", "");
        if s.len() == before {
            return s;
        }
    }
}

/// A chapter with less than 200 characters of text is an error/paywall page, never a real chapter.
pub fn is_real_chapter(xhtml: &str) -> bool {
    let mut in_tag = false;
    let n = xhtml
        .chars()
        .filter(|c| match c {
            '<' => {
                in_tag = true;
                false
            }
            '>' => {
                in_tag = false;
                false
            }
            c => !in_tag && !c.is_whitespace(),
        })
        .count();
    n >= 200
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_scripts_attributes_and_images() {
        let x = sanitize("<div onclick='x()'>Salut <script>alert(1)</script><b>toi</b><img src=x></div><iframe><p>no</p></iframe>");
        assert_eq!(x, "<p>Salut <b>toi</b></p>");
    }

    #[test]
    fn escapes_text_and_angle_brackets() {
        assert_eq!(
            sanitize("<p>a &lt;b&gt; &amp; \"c\" 5 < 6</p>"),
            "<p>a &lt;b&gt; &amp; &quot;c&quot; 5 &lt; 6</p>"
        );
        assert_eq!(xml_escape("x\u{0}y\u{b}<"), "xy&lt;");
    }

    #[test]
    fn output_is_well_formed_xml() {
        let x = sanitize("<p>un<p>deux <i>it<b>gras</i> fin<br>\n<hr><li>orphan</ul>");
        let doc = format!("<r>{x}</r>");
        let mut r = quick_xml::Reader::from_str(&doc);
        loop {
            match r.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{e}: {x}"),
            }
        }
    }

    #[test]
    fn real_chapter_threshold() {
        assert!(!is_real_chapter("<p>Réservé aux abonnés</p>"));
        assert!(is_real_chapter(&format!("<p>{}</p>", "mot ".repeat(80))));
    }
}
