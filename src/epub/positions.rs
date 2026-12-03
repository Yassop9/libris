//! KOReader reading positions (xpointers) carried from an EPUB to its optimised version: each
//! position is found again by the same element (tag, text, rank); a removed empty element leads
//! to the content that followed it. A position that cannot be found maps to `None`.
use super::book::{Book, Opened};
use super::dom::{self, norm, El};
use std::collections::HashMap;
use std::path::Path;

struct Xp {
    fragment: usize,
    /// Steps below `<body>`: (tag, 1-based index among same-tag siblings).
    steps: Vec<(String, usize)>,
    /// `/text().12`, `.0`, ...
    tail: String,
}

fn parse(xp: &str) -> Option<Xp> {
    let rest = xp.strip_prefix("/body/DocFragment[")?;
    let (n, rest) = rest.split_once(']')?;
    let mut rest = rest.strip_prefix("/body")?;
    let mut steps = vec![];
    while let Some(after) = rest.strip_prefix('/') {
        if after.starts_with("text()") {
            break;
        }
        let end = after.find(['/', '[', '.']).unwrap_or(after.len());
        let name = &after[..end];
        if name.is_empty() || !name.chars().next()?.is_ascii_alphabetic() {
            return None;
        }
        let mut index = 1;
        let mut tail = &after[end..];
        if let Some(inner) = tail.strip_prefix('[') {
            let (digits, t) = inner.split_once(']')?;
            index = digits.parse().ok()?;
            tail = t;
        }
        steps.push((name.to_lowercase(), index));
        rest = tail;
    }
    let fragment = n.parse().ok()?;
    let ok = rest.is_empty()
        || rest.starts_with('.') && rest[1..].bytes().all(|b| b.is_ascii_digit())
        || rest.starts_with("/text()");
    ok.then(|| Xp {
        fragment,
        steps,
        tail: rest.to_string(),
    })
}

type Path_ = Vec<usize>;

fn at<'a>(mut e: &'a El, path: &[usize]) -> &'a El {
    for &i in path {
        e = e.children().nth(i).expect("path built from this tree");
    }
    e
}

fn follow(body: &El, steps: &[(String, usize)]) -> Option<Path_> {
    let (mut e, mut path) = (body, vec![]);
    for (name, index) in steps {
        let (i, child) = e
            .children()
            .enumerate()
            .filter(|(_, c)| &c.ln == name)
            .nth(index.checked_sub(1)?)?;
        path.push(i);
        e = child;
    }
    Some(path)
}

fn steps_of(body: &El, path: &[usize]) -> String {
    let (mut e, mut out) = (body, String::new());
    for &i in path {
        let child = e.children().nth(i).expect("path built from this tree");
        let same: Vec<_> = e.children().filter(|c| c.ln == child.ln).collect();
        out.push('/');
        out.push_str(&child.ln);
        if same.len() > 1 {
            let n = e.children().take(i).filter(|c| c.ln == child.ln).count() + 1;
            out.push_str(&format!("[{n}]"));
        }
        e = child;
    }
    out
}

type Key = (String, String, String);

/// Every element in reading order with its path, key and rank among identical keys.
fn keyed(body: &El) -> Vec<(Path_, Key, usize)> {
    fn go(
        e: &El,
        path: &mut Path_,
        seen: &mut HashMap<Key, usize>,
        out: &mut Vec<(Path_, Key, usize)>,
    ) {
        for (i, c) in e.children().enumerate() {
            path.push(i);
            let src = if c.attr("src").is_empty() {
                c.attr("id")
            } else {
                c.attr("src")
            };
            let key = (c.ln.clone(), norm(&c.text_read()), src.to_string());
            let n = seen.entry(key.clone()).or_insert(0);
            *n += 1;
            out.push((path.clone(), key, *n));
            go(c, path, seen, out);
            path.pop();
        }
    }
    let mut out = vec![];
    go(body, &mut vec![], &mut HashMap::new(), &mut out);
    out
}

fn bodies(path: &Path) -> Option<(Vec<String>, Book)> {
    match Book::open_with(path, true).ok()? {
        Opened::Book(b) => Some((b.spine.clone(), *b)),
        Opened::Skip(_) => None,
    }
}

fn body_of(book: &mut Book, href: &str) -> Option<El> {
    let data = book.read(href)?;
    let (_, root) = dom::parse(
        std::str::from_utf8(&data)
            .ok()?
            .trim_start_matches('\u{feff}'),
    )
    .ok()?;
    if root.ln == "body" {
        return Some(root);
    }
    root.find("body").cloned()
}

pub fn transpose(old: &Path, new: &Path, xpointers: &[String]) -> HashMap<String, Option<String>> {
    let all_lost = || xpointers.iter().map(|x| (x.clone(), None)).collect();
    let (Some((spine_a, mut a)), Some((spine_b, mut b))) = (bodies(old), bodies(new)) else {
        return all_lost();
    };
    if spine_a != spine_b {
        return all_lost();
    }
    let mut cache: HashMap<usize, Option<(El, El)>> = HashMap::new();
    let mut out = HashMap::new();
    for xp in xpointers {
        let moved = parse(xp).and_then(|p| {
            let docs = cache.entry(p.fragment).or_insert_with(|| {
                let href = spine_a.get(p.fragment.checked_sub(1)?)?;
                Some((body_of(&mut a, href)?, body_of(&mut b, href)?))
            });
            let (ba, bb) = docs.as_ref()?;
            if p.steps.is_empty() {
                return Some(xp.clone());
            }
            let target = follow(ba, &p.steps)?;
            let (ka, kb) = (keyed(ba), keyed(bb));
            let rank = ka.iter().position(|(path, _, _)| *path == target)?;
            let index_b: HashMap<(&Key, usize), &Path_> =
                kb.iter().map(|(path, k, n)| ((k, *n), path)).collect();
            let found = ka[rank..]
                .iter()
                .filter(|(_, k, _)| !(k.1.is_empty() && k.2.is_empty())) // an empty element may have been removed
                .find_map(|(_, k, n)| index_b.get(&(k, *n)).copied())?;
            let same = {
                let (_, k, n) = &ka[rank];
                (!(k.1.is_empty() && k.2.is_empty())).then(|| index_b.get(&(k, *n)).copied())
                    == Some(Some(found))
            };
            let tail = if same {
                p.tail.clone()
            } else {
                let el = at(bb, found);
                if matches!(el.ln.as_str(), "img" | "image" | "svg" | "hr" | "br")
                    || norm(&el.text()).is_empty()
                {
                    ".0".into()
                } else {
                    "/text().0".into()
                }
            };
            Some(format!(
                "/body/DocFragment[{}]/body{}{tail}",
                p.fragment,
                steps_of(bb, found)
            ))
        });
        out.insert(xp.clone(), moved);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_koreader_xpointers() {
        let p = parse("/body/DocFragment[3]/body/div/p[12]/text().5").unwrap();
        assert_eq!(
            (p.fragment, p.steps.len(), p.tail.as_str()),
            (3, 2, "/text().5")
        );
        assert_eq!(p.steps[1], ("p".into(), 12));
        assert!(parse("/body/DocFragment[3]/body").unwrap().steps.is_empty());
        assert_eq!(parse("/body/DocFragment[1]/body/p.0").unwrap().tail, ".0");
        assert!(parse("/html/body").is_none());
    }
}
