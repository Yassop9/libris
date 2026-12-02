//! Tiny forgiving HTML tokenizer and DOM, enough for chapter sanitizing and the Yarashii pages.
//! No dependency: quick-xml is an XML parser and rejects real-world HTML.

pub enum Token {
    Start {
        tag: String,
        attrs: Vec<(String, String)>,
    },
    End(String),
    /// Entity-decoded text.
    Text(String),
}

const RAW_TEXT: [&str; 2] = ["script", "style"];

pub fn tokenize(src: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    let b = src.as_bytes();
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &src[i..];
        let (consumed, token) = if rest.starts_with("<!--") {
            (rest.find("-->").map_or(rest.len(), |e| e + 3), None)
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            (rest.find('>').map_or(rest.len(), |e| e + 1), None)
        } else if let Some(r) = rest.strip_prefix("</") {
            match r.find('>') {
                Some(e) if r.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                    let name = r[..e].trim().to_ascii_lowercase();
                    (e + 3, Some(Token::End(name)))
                }
                _ => (1, None),
            }
        } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            match tag_end(rest) {
                Some(e) => (e + 1, Some(parse_start(&rest[1..e]))),
                None => (rest.len(), None),
            }
        } else {
            i += 1; // a lone "<" is text
            continue;
        };
        if consumed == 1 && token.is_none() && rest.starts_with("</") {
            i += 1;
            continue;
        }
        push_text(&mut out, &src[text_start..i]);
        i += consumed;
        text_start = i;
        if let Some(t) = token {
            let raw = match &t {
                Token::Start { tag, .. } => RAW_TEXT.contains(&tag.as_str()).then(|| tag.clone()),
                _ => None,
            };
            out.push(t);
            if let Some(tag) = raw {
                let close = format!("</{tag}");
                let end = src[i..]
                    .to_ascii_lowercase()
                    .find(&close)
                    .map_or(src.len(), |e| i + e);
                i = end; // raw text content is dropped
                text_start = i;
            }
        }
    }
    push_text(&mut out, &src[text_start.min(src.len())..]);
    out
}

fn push_text(out: &mut Vec<Token>, s: &str) {
    if !s.is_empty() {
        out.push(Token::Text(decode_entities(s)));
    }
}

/// Index of the closing `>` of a start tag, ignoring `>` inside quoted attribute values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

fn parse_start(inner: &str) -> Token {
    let inner = inner.trim_end_matches('/');
    let name_end = inner
        .find(|c: char| c.is_whitespace())
        .unwrap_or(inner.len());
    let tag = inner[..name_end].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = inner[name_end..].trim_start();
    while !rest.is_empty() {
        let key_end = rest
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut value = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let end = r[1..].find(q).map_or(r.len(), |e| e + 1);
                value = r[1..end].to_string();
                rest = r[(end + 1).min(r.len())..].trim_start();
            } else {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                value = r[..end].to_string();
                rest = r[end..].trim_start();
            }
        }
        if !key.is_empty() {
            attrs.push((key, decode_entities(&value)));
        } else if let Some(c) = rest.chars().next() {
            rest = rest[c.len_utf8()..].trim_start(); // stray char: skip, never loop forever
        }
    }
    Token::Start { tag, attrs }
}

pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let decoded = rest
            .find(';')
            .filter(|e| *e <= 10)
            .and_then(|e| entity(&rest[1..e]).map(|c| (c, e)));
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let code = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => n.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "hellip" => '…',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "ndash" => '–',
        "mdash" => '—',
        "eacute" => 'é',
        "egrave" => 'è',
        "agrave" => 'à',
        "ecirc" => 'ê',
        "ccedil" => 'ç',
        _ => return None,
    })
}

// ---------------------------------------------------------------- DOM

pub const VOID: [&str; 14] = [
    "br", "img", "hr", "meta", "link", "input", "source", "wbr", "area", "col", "embed", "param",
    "track", "base",
];

pub struct Node {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    parent: Option<usize>,
    children: Vec<Child>,
}

enum Child {
    Text(String),
    Node(usize),
}

pub struct Dom {
    nodes: Vec<Node>,
}

impl Dom {
    pub fn parse(src: &str) -> Dom {
        let mut dom = Dom {
            nodes: vec![Node {
                tag: "#doc".into(),
                attrs: vec![],
                parent: None,
                children: vec![],
            }],
        };
        let mut cur = 0;
        for t in tokenize(src) {
            match t {
                Token::Start { tag, attrs } => {
                    let id = dom.nodes.len();
                    let void = VOID.contains(&tag.as_str());
                    dom.nodes.push(Node {
                        tag,
                        attrs,
                        parent: Some(cur),
                        children: vec![],
                    });
                    dom.nodes[cur].children.push(Child::Node(id));
                    if !void {
                        cur = id;
                    }
                }
                Token::End(tag) => {
                    let mut n = Some(cur);
                    while let Some(i) = n.filter(|i| dom.nodes[*i].tag != tag) {
                        n = dom.nodes[i].parent;
                    }
                    if let Some(p) = n.and_then(|i| dom.nodes[i].parent) {
                        cur = p;
                    }
                }
                Token::Text(s) => dom.nodes[cur].children.push(Child::Text(s)),
            }
        }
        dom
    }

    /// Descendants of `root` in document order, optionally filtered by tag and class.
    pub fn find(&self, root: usize, tag: Option<&str>, class: Option<&str>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = vec![root];
        while let Some(id) = stack.pop() {
            for c in self.nodes[id].children.iter().rev() {
                if let Child::Node(n) = c {
                    stack.push(*n);
                }
            }
            if id != root {
                let n = &self.nodes[id];
                if tag.is_none_or(|t| n.tag == t) && class.is_none_or(|c| self.has_class(id, c)) {
                    out.push(id);
                }
            }
        }
        out
    }

    pub fn all(&self, tag: Option<&str>, class: Option<&str>) -> Vec<usize> {
        self.find(0, tag, class)
    }

    pub fn attr(&self, id: usize, name: &str) -> Option<&str> {
        self.nodes[id]
            .attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn tag(&self, id: usize) -> &str {
        &self.nodes[id].tag
    }

    pub fn has_class(&self, id: usize, class: &str) -> bool {
        self.attr(id, "class")
            .is_some_and(|c| c.split_whitespace().any(|x| x == class))
    }

    pub fn has_child_tag(&self, id: usize, tag: &str) -> bool {
        self.nodes[id]
            .children
            .iter()
            .any(|c| matches!(c, Child::Node(n) if self.nodes[*n].tag == tag))
    }

    /// Text content; `<br>` becomes a newline.
    pub fn text(&self, id: usize) -> String {
        let mut out = String::new();
        for c in &self.nodes[id].children {
            match c {
                Child::Text(t) => out.push_str(t),
                Child::Node(n) if self.nodes[*n].tag == "br" => out.push('\n'),
                Child::Node(n) => out.push_str(&self.text(*n)),
            }
        }
        out
    }
}

/// Collapses whitespace runs (incl. nbsp) and trims.
pub fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_entities_and_ignores_unknown() {
        assert_eq!(
            decode_entities("a &amp; b &#233; &#x41; &unknown; &"),
            "a & b é A &unknown; &"
        );
    }

    #[test]
    fn dom_survives_unclosed_tags_and_drops_scripts() {
        let d =
            Dom::parse("<div class='a b'><p>un<br>deux<script>var x='<p>';</script></div><p>trois");
        let ps = d.all(Some("p"), None);
        assert_eq!(ps.len(), 2);
        assert_eq!(d.text(ps[0]), "un\ndeux");
        assert!(d.has_class(d.all(Some("div"), Some("b"))[0], "a"));
    }

    #[test]
    fn quoted_gt_in_attribute_does_not_end_tag() {
        let d = Dom::parse("<a href=\"x>y\" title='t'>lien</a>");
        let a = d.all(Some("a"), None)[0];
        assert_eq!(d.attr(a, "href"), Some("x>y"));
        assert_eq!(d.text(a), "lien");
    }
}
