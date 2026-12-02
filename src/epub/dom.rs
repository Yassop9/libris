//! Minimal XML tree on top of quick-xml. Text and attribute values stay in their raw
//! (escaped) form so that untouched parts serialize back unchanged.
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Clone, Debug)]
pub enum Node {
    Text(String),
    Cdata(String),
    Raw(String),
    El(El),
}

#[derive(Clone, Debug)]
pub struct El {
    pub name: String,
    /// Lowercase name without prefix.
    pub ln: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
    pub selfclose: bool,
}

// Empty elements of these must be written <x></x>: HTML parsers ignore the "/>".
const NON_VOID: &[&str] = &[
    "p",
    "div",
    "span",
    "a",
    "i",
    "b",
    "em",
    "strong",
    "script",
    "style",
    "title",
    "td",
    "th",
    "li",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "blockquote",
    "table",
    "tr",
    "body",
    "head",
    "textarea",
];

pub const BLOCKS: &[&str] = &[
    "p",
    "div",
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
    "table",
    "figure",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "pre",
    "hr",
    "dl",
    "center",
    "nav",
];

pub fn is_block(ln: &str) -> bool {
    BLOCKS.contains(&ln)
}

impl El {
    pub fn new(name: &str, attrs: &[(&str, &str)]) -> El {
        El {
            name: name.into(),
            ln: name.to_lowercase(),
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            kids: vec![],
            selfclose: false,
        }
    }

    pub fn attr(&self, key: &str) -> &str {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map_or("", |(_, v)| v.as_str())
    }

    pub fn set_attr(&mut self, key: &str, val: String) {
        match self.attrs.iter_mut().find(|(k, _)| k == key) {
            Some(a) => a.1 = val,
            None => self.attrs.push((key.into(), val)),
        }
    }

    pub fn classes(&self) -> Vec<String> {
        unescape(self.attr("class"))
            .split_whitespace()
            .map(String::from)
            .collect()
    }

    /// Returns true when the class was actually added.
    pub fn add_class(&mut self, class: &str) -> bool {
        let mut cl = self.classes();
        if cl.iter().any(|c| c == class) {
            return false;
        }
        cl.push(class.into());
        self.set_attr("class", cl.join(" "));
        true
    }

    pub fn children(&self) -> impl Iterator<Item = &El> {
        self.kids
            .iter()
            .filter_map(|n| if let Node::El(e) = n { Some(e) } else { None })
    }

    /// All descendant elements, document order (self excluded).
    pub fn descendants(&self) -> Vec<&El> {
        fn go<'a>(e: &'a El, out: &mut Vec<&'a El>) {
            for c in e.children() {
                out.push(c);
                go(c, out);
            }
        }
        let mut out = vec![];
        go(self, &mut out);
        out
    }

    pub fn find(&self, ln: &str) -> Option<&El> {
        self.descendants().into_iter().find(|e| e.ln == ln)
    }

    /// Concatenated character data, entities decoded.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s, false);
        s
    }

    /// Text as read: block boundaries and <br> separate words.
    pub fn text_read(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s, true);
        s
    }

    fn collect_text(&self, out: &mut String, spaced: bool) {
        let sep = spaced
            && (is_block(&self.ln) || matches!(self.ln.as_str(), "br" | "td" | "th" | "dt" | "dd"));
        if sep {
            out.push(' ');
        }
        for k in &self.kids {
            match k {
                Node::Text(t) => out.push_str(&unescape(t)),
                Node::Cdata(t) => out.push_str(t),
                Node::El(e) => e.collect_text(out, spaced),
                Node::Raw(_) => {}
            }
        }
        if sep {
            out.push(' ');
        }
    }

    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push_str(&format!(" {k}=\"{}\"", v.replace('"', "&quot;")));
        }
        if self.kids.is_empty() && self.selfclose && !NON_VOID.contains(&self.ln.as_str()) {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for k in &self.kids {
            match k {
                Node::Text(t) | Node::Raw(t) => out.push_str(t),
                Node::Cdata(t) => out.push_str(&format!("<![CDATA[{t}]]>")),
                Node::El(e) => e.write(out),
            }
        }
        out.push_str(&format!("</{}>", self.name));
    }
}

fn element(e: &BytesStart) -> Result<El, String> {
    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let mut el = El::new(&name, &[]);
    el.ln = name.rsplit(':').next().unwrap_or("").to_lowercase();
    for a in e.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        el.attrs.push((
            String::from_utf8_lossy(a.key.as_ref()).into_owned(),
            String::from_utf8_lossy(&a.value).into_owned(),
        ));
    }
    Ok(el)
}

fn attach(el: El, stack: &mut [El], root: &mut Option<El>) {
    match stack.last_mut() {
        Some(p) => p.kids.push(Node::El(el)),
        None => *root = Some(el),
    }
}

/// Returns (everything before the root element, root). Errors on anything not well-formed.
pub fn parse(src: &str) -> Result<(String, El), String> {
    let mut reader = Reader::from_str(src);
    let mut stack: Vec<El> = vec![];
    let mut root: Option<El> = None;
    let mut prologue = 0;
    loop {
        let pos = reader.buffer_position() as usize;
        let ev = reader
            .read_event()
            .map_err(|e| format!("XML invalide : {e}"))?;
        let leaf = match ev {
            Event::Start(e) => {
                if stack.is_empty() {
                    if root.is_some() {
                        return Err("plusieurs éléments racine".into());
                    }
                    prologue = pos;
                }
                stack.push(element(&e)?);
                None
            }
            Event::Empty(e) => {
                if stack.is_empty() {
                    prologue = pos;
                }
                let mut el = element(&e)?;
                el.selfclose = true;
                attach(el, &mut stack, &mut root);
                None
            }
            Event::End(_) => {
                let el = stack.pop().ok_or("balise fermante inattendue")?;
                attach(el, &mut stack, &mut root);
                None
            }
            Event::Text(t) => Some(Node::Text(String::from_utf8_lossy(&t).into_owned())),
            Event::CData(c) => Some(Node::Cdata(String::from_utf8_lossy(&c).into_owned())),
            Event::Comment(c) => Some(Node::Raw(format!("<!--{}-->", String::from_utf8_lossy(&c)))),
            Event::PI(c) => Some(Node::Raw(format!("<?{}?>", String::from_utf8_lossy(&c)))),
            Event::Eof => break,
            _ => None,
        };
        if let (Some(n), Some(p)) = (leaf, stack.last_mut()) {
            p.kids.push(n);
        }
    }
    if !stack.is_empty() {
        return Err("document XML tronqué".into());
    }
    root.map(|r| (src[..prologue].to_string(), r))
        .ok_or_else(|| "aucun élément racine".into())
}

/// XML entities plus numeric references; unknown (HTML) entities are kept verbatim.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|&e| e <= 10);
        let ch = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn invisible(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}')
}

/// Whitespace-normalised visible text.
pub fn norm(s: &str) -> String {
    s.split(invisible)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
