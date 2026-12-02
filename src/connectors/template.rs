//! Declarative field extraction: dotted JSON paths (`a.b.0`) and `{path}` templates. No code runs.
use serde_json::Value;

pub fn path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, key| match v {
        Value::Array(items) => items.get(key.parse::<usize>().ok()?),
        Value::Object(map) => map.get(key),
        _ => None,
    })
}

/// Strings and numbers as text; a list becomes its first two items joined by ", " (authors).
fn text(value: &Value) -> Option<String> {
    let t = match value {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => items
            .iter()
            .filter_map(text)
            .take(2)
            .collect::<Vec<_>>()
            .join(", "),
        _ => return None,
    };
    (!t.is_empty()).then_some(t)
}

/// Percent-encodes everything but unreserved characters and `/`.
pub fn encode(raw: &str) -> String {
    raw.bytes()
        .map(|b| match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A spec containing `{…}` is a template (values are URL-encoded, a missing value yields None);
/// anything else is a plain path.
pub fn resolve(spec: &str, item: &Value) -> Option<String> {
    if !spec.contains('{') {
        return path(item, spec).and_then(text);
    }
    let mut out = String::new();
    let mut rest = spec;
    while let Some((head, tail)) = rest.split_once('{') {
        let (name, after) = tail.split_once('}')?;
        out.push_str(head);
        out.push_str(&encode(&text(path(item, name)?)?));
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths_and_templates() {
        let item = json!({"a":{"b":[{"c":"x"}]}, "title":"Les Misérables", "authors":["Hugo","Dumas","Z"], "key":"/works/OL1W", "n":3, "cover_i": 12});
        assert_eq!(resolve("a.b.0.c", &item).as_deref(), Some("x"));
        assert_eq!(resolve("authors", &item).as_deref(), Some("Hugo, Dumas"));
        assert_eq!(resolve("n", &item).as_deref(), Some("3"));
        assert_eq!(resolve("a.b.5.c", &item), None);
        assert_eq!(
            resolve("https://o.org{key}", &item).as_deref(),
            Some("https://o.org/works/OL1W")
        );
        assert_eq!(
            resolve("https://c.org/{cover_i}-M.jpg", &item).as_deref(),
            Some("https://c.org/12-M.jpg")
        );
        assert_eq!(resolve("https://c.org/{missing}", &item), None);
        assert_eq!(
            resolve("https://c.org/s?q={title}", &item).as_deref(),
            Some("https://c.org/s?q=Les%20Mis%C3%A9rables")
        );
        // Values cannot inject URL structure.
        let evil = json!({"t": "a&b=c#d?e"});
        assert_eq!(
            resolve("https://c.org/?q={t}", &evil).as_deref(),
            Some("https://c.org/?q=a%26b%3Dc%23d%3Fe")
        );
    }
}
