//! Simple stylesheet reading, the marked rule block, and image size sniffing.
use std::collections::HashMap;

pub type Rules = HashMap<String, HashMap<String, String>>;

// Same marker as the Python tool, so books it already processed are recognised.
const START: &str = "/* vivlio-koreader v";
const END: &str = "/* fin vivlio-koreader */";
const MARKER: &str =
    "/* vivlio-koreader v1 : ajouté par le Gestionnaire Vivlio (lecture KOReader) */";

pub fn has_marker(css: &str) -> bool {
    css.contains(MARKER)
}

fn strip_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
    }
    out + rest
}

/// {class: {property: value}} for simple ".class" / "tag.class" selectors only.
pub fn rules(css: &str) -> Rules {
    let mut out = Rules::new();
    for part in strip_comments(css).split('}') {
        let Some((before, body)) = part.rsplit_once('{') else {
            continue;
        };
        let decl: HashMap<String, String> = body
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_lowercase()))
            .collect();
        let selectors = before.rsplit('{').next().unwrap_or("");
        for sel in selectors.split(',') {
            let sel = sel
                .trim()
                .trim_start_matches(|c: char| c.is_ascii_alphanumeric());
            if let Some(class) = sel.strip_prefix('.') {
                if !class.is_empty()
                    && class
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
                {
                    out.entry(class.to_string())
                        .or_default()
                        .extend(decl.clone());
                }
            }
        }
    }
    out
}

fn split_unit(tok: &str) -> Option<(f64, &str)> {
    let i = tok
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(tok.len());
    Some((tok[..i].parse().ok()?, &tok[i..]))
}

pub fn fixed_size(d: &HashMap<String, String>) -> bool {
    ["width", "height"].iter().any(|k| {
        d.get(*k)
            .and_then(|v| split_unit(v.trim()))
            .is_some_and(|(_, u)| matches!(u, "pt" | "px" | "in" | "cm" | "mm" | "pc"))
    })
}

pub fn fixed_margin(d: &HashMap<String, String>) -> bool {
    const KEYS: [&str; 6] = [
        "margin",
        "margin-left",
        "margin-right",
        "padding",
        "padding-left",
        "padding-right",
    ];
    d.iter()
        .filter(|(k, _)| KEYS.contains(&k.as_str()))
        .any(|(_, v)| {
            v.split_whitespace().filter_map(split_unit).any(|(n, u)| {
                n != 0.0 && matches!(u, "pt" | "px" | "in" | "cm" | "mm" | "pc" | "em" | "%")
            })
        })
}

pub fn block() -> String {
    [
        "",
        MARKER,
        "img.vivlio-illu { display: block !important; float: none !important; width: auto !important; height: auto !important; max-width: 100% !important; max-height: 82vh !important; margin: 0.6em auto !important; }",
        ".vivlio-bloc-illu { text-indent: 0 !important; text-align: center !important; height: auto !important; width: auto !important; float: none !important; margin: 0.4em 0 !important; }",
        "body.vivlio-corps { margin-left: 0 !important; margin-right: 0 !important; padding-left: 0 !important; padding-right: 0 !important; }",
        ".vivlio-ancre { margin: 0 !important; padding: 0 !important; height: 0 !important; line-height: 0 !important; font-size: 0 !important; }",
        END,
        "",
    ]
    .join("\n")
}

/// Appends (or replaces) the marked block at the end: two passes give the same result.
pub fn with_block(css: &str) -> String {
    let mut css = css.to_string();
    if let Some(i) = css.find(START) {
        let tail = css[i..]
            .find(END)
            .map_or(String::new(), |j| css[i + j + END.len()..].to_string());
        css = css[..i].trim_end_matches('\n').to_string() + &tail;
    }
    css.trim_end_matches('\n').to_string() + "\n" + &block()
}

/// (width, height) of PNG / GIF / JPEG / WebP (VP8, VP8X) data.
pub fn image_size(d: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| {
        d.get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let le16 = |i: usize| {
        d.get(i..i + 2)
            .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let le24 = |i: usize| {
        d.get(i..i + 3)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]))
    };
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") {
        return Some((le16(6)?, le16(8)?));
    }
    if d.len() > 30 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        return match &d[12..16] {
            b"VP8X" => Some((1 + le24(24)?, 1 + le24(27)?)),
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            _ => None,
        };
    }
    if d.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 9 < d.len() {
            if d[i] != 0xff {
                i += 1;
                continue;
            }
            let m = d[i + 1];
            if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                let h = u32::from(u16::from_be_bytes([d[i + 5], d[i + 6]]));
                let w = u32::from(u16::from_be_bytes([d[i + 7], d[i + 8]]));
                return Some((w, h));
            }
            if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                i += 2;
                continue;
            }
            i += 2 + usize::from(u16::from_be_bytes([d[i + 2], d[i + 3]]));
        }
    }
    None
}
