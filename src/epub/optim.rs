//! KOReader-friendly clean-ups of one XHTML document (port of the Python "equilibre" profile).
use super::book::resolve;
use super::css::{self, Rules};
use super::dom::{is_block, norm, El, Node};
use super::options::{Options, Spaces};
use std::collections::HashMap;

#[derive(Default)]
pub struct Journal {
    pub empty_blocks: usize,
    pub anchors_kept: usize,
    pub trailing_br: usize,
    pub images: usize,
    pub small_images: usize,
    pub margins: usize,
}

pub struct Ctx<'a> {
    pub doc: &'a str,
    pub css: &'a Rules,
    pub dims: &'a HashMap<String, (u32, u32)>,
    /// Without a linked stylesheet our rules would never apply, so class-based fixes are skipped.
    pub has_sheet: bool,
    pub opts: &'a Options,
}

const OBJECTS: &[&str] = &[
    "img", "svg", "image", "object", "embed", "video", "audio", "iframe", "canvas", "math",
    "input", "hr", "table", "picture", "source",
];
const ALLOWED_EMPTY: &[&str] = &[
    "br", "span", "b", "i", "em", "strong", "font", "small", "big", "u", "s", "sup", "sub", "a",
    "p", "div",
];

#[derive(PartialEq, Clone, Copy)]
enum Cls {
    Anchor,
    Title,
    Separator,
    Illustration,
    TextIllustration,
    Spacing,
    Narrative,
    Dialogue,
    Emphasis,
    Other,
}

fn is_text(c: Cls) -> bool {
    matches!(c, Cls::Narrative | Cls::Dialogue | Cls::Emphasis)
}

fn has_class(e: &El, c: &str) -> bool {
    e.classes().iter().any(|x| x == c)
}

fn is_empty_block(e: &El) -> bool {
    if !matches!(e.ln.as_str(), "p" | "div")
        || has_class(e, "vivlio-ancre")
        || !norm(&e.text()).is_empty()
    {
        return false;
    }
    e.descendants().iter().all(|d| {
        ALLOWED_EMPTY.contains(&d.ln.as_str())
            && !OBJECTS.contains(&d.ln.as_str())
            && (d.ln != "a" || d.attr("href").is_empty())
    })
}

fn subtitle(e: &El, css: &Rules) -> bool {
    let t = norm(&e.text());
    if t.is_empty() || t.chars().count() > 60 || css.is_empty() {
        return false;
    }
    let mut d: HashMap<&str, &str> = HashMap::new();
    for c in e.classes() {
        if let Some(r) = css.get(&c) {
            d.extend(r.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        }
    }
    let size = d.get("font-size").and_then(|s| {
        let n: f64 = s.trim_end_matches(['e', 'm', '%']).parse().ok()?;
        (s.ends_with("em") || s.ends_with('%')).then_some(if s.ends_with('%') {
            n / 100.0
        } else {
            n
        })
    });
    d.get("text-align") == Some(&"center")
        && matches!(
            d.get("font-weight"),
            Some(&"bold" | &"700" | &"800" | &"900")
        )
        && size.is_some_and(|s| s >= 1.1)
}

fn classify(e: &El, css: &Rules) -> Cls {
    if has_class(e, "vivlio-ancre") {
        return Cls::Anchor;
    }
    if matches!(e.ln.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        return Cls::Title;
    }
    if e.ln == "hr" {
        return Cls::Separator;
    }
    let text = norm(&e.text());
    if ["img", "svg", "image"].contains(&e.ln.as_str())
        || e.descendants()
            .iter()
            .any(|d| ["img", "svg", "image"].contains(&d.ln.as_str()))
    {
        return if text.is_empty() {
            Cls::Illustration
        } else {
            Cls::TextIllustration
        };
    }
    if is_empty_block(e) {
        return Cls::Spacing;
    }
    if subtitle(e, css) {
        return Cls::Title;
    }
    if text.is_empty() {
        return Cls::Other;
    }
    const SEP: &str = "*•·◆◇◈♦✦✧❖⁂§~—–-_=#+o0O◎●○■□▪▫※";
    if text.chars().count() <= 12 && text.chars().all(|c| c.is_whitespace() || SEP.contains(c)) {
        return Cls::Separator;
    }
    let bold: String = e
        .descendants()
        .iter()
        .filter(|b| matches!(b.ln.as_str(), "b" | "strong"))
        .map(|b| b.text())
        .collect();
    if norm(&bold) == text {
        return Cls::Emphasis;
    }
    if text.starts_with(['—', '–', '-', '«', '"', '“', '‹']) {
        return Cls::Dialogue;
    }
    Cls::Narrative
}

fn is_container(e: &El) -> bool {
    e.ln == "body"
        || (e.ln == "div"
            && e.children().next().is_some()
            && e.children().all(|c| is_block(&c.ln))
            && !is_empty_block(e))
}

/// Runs of empty blocks among the element children of `e`: (kid indexes, class before, class after).
fn runs(e: &El, css: &Rules) -> Vec<(Vec<usize>, Option<Cls>, Option<Cls>)> {
    let els: Vec<(usize, &El)> = e
        .kids
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            if let Node::El(c) = n {
                Some((i, c))
            } else {
                None
            }
        })
        .collect();
    let mut out = vec![];
    let mut i = 0;
    while i < els.len() {
        if !is_empty_block(els[i].1) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < els.len() && is_empty_block(els[j].1) {
            j += 1;
        }
        let before = (i > 0).then(|| classify(els[i - 1].1, css));
        let after = (j < els.len()).then(|| classify(els[j].1, css));
        out.push((els[i..j].iter().map(|x| x.0).collect(), before, after));
        i = j;
    }
    out
}

fn stats(e: &El, css: &Rules, acc: &mut (usize, usize)) {
    if is_container(e) {
        acc.0 += e.children().filter(|c| is_text(classify(c, css))).count();
        acc.1 += runs(e, css)
            .iter()
            .filter(|(v, a, p)| v.len() == 1 && a.is_some_and(is_text) && p.is_some_and(is_text))
            .count();
    }
    e.children().for_each(|c| stats(c, css, acc));
}

/// Never guess: an isolated blank between two text paragraphs may be a scene break, so it stays
/// unless the book puts one everywhere (conversion artefact).
fn to_remove(
    runs: Vec<(Vec<usize>, Option<Cls>, Option<Cls>)>,
    systematic: bool,
    mode: Spaces,
) -> Vec<usize> {
    let mut out = vec![];
    for (v, before, after) in runs {
        let edge = before.is_none() || after.is_none();
        let near_media = [before, after]
            .iter()
            .flatten()
            .any(|c| matches!(c, Cls::Illustration | Cls::TextIllustration | Cls::Title));
        if edge || near_media || (v.len() < 3 && mode == Spaces::Tous) {
            out.extend(v);
        } else if v.len() >= 3 {
            out.extend(&v[1..]); // keep a single blank, as a simulated blank page
        } else if mode == Spaces::Adaptatif && systematic {
            out.extend(v);
        } else if mode == Spaces::Adaptatif && v.len() == 2 {
            out.extend(&v[1..]);
        }
    }
    out
}

fn ids_of(e: &El) -> Vec<String> {
    std::iter::once(e)
        .chain(e.descendants())
        .filter(|x| !x.attr("id").is_empty())
        .map(|x| x.attr("id").to_string())
        .collect()
}

fn anchor(tag: &str, id: String) -> Node {
    Node::El(El::new(tag, &[("id", &id), ("class", "vivlio-ancre")]))
}

fn clean_blocks(e: &mut El, css: &Rules, systematic: bool, mode: Spaces, j: &mut Journal) -> usize {
    let mut n = 0;
    if is_container(e) {
        let kill = to_remove(runs(e, css), systematic, mode);
        if !kill.is_empty() {
            for (i, k) in std::mem::take(&mut e.kids).into_iter().enumerate() {
                match (&k, kill.contains(&i)) {
                    (Node::El(c), true) => {
                        for id in ids_of(c) {
                            e.kids.push(anchor("div", id)); // link/TOC targets must survive
                            j.anchors_kept += 1;
                        }
                        j.empty_blocks += 1;
                        n += 1;
                    }
                    _ => e.kids.push(k),
                }
            }
        }
    }
    for k in &mut e.kids {
        if let Node::El(c) = k {
            n += clean_blocks(c, css, systematic, mode, j);
        }
    }
    n
}

fn strip_trailing_br(e: &mut El, j: &mut Journal) -> usize {
    let mut n = 0;
    if matches!(e.ln.as_str(), "p" | "div" | "li") && !norm(&e.text()).is_empty() {
        n += drop_last_br(e, j);
    }
    for k in &mut e.kids {
        if let Node::El(c) = k {
            n += strip_trailing_br(c, j);
        }
    }
    n
}

fn drop_last_br(e: &mut El, j: &mut Journal) -> usize {
    let Some(i) = e
        .kids
        .iter()
        .rposition(|k| !matches!(k, Node::Text(t) if norm(t).is_empty()))
    else {
        return 0;
    };
    let Node::El(last) = &mut e.kids[i] else {
        return 0;
    };
    if last.ln == "br" {
        let id = last.attr("id").to_string();
        e.kids.remove(i);
        if !id.is_empty() {
            e.kids.insert(i, anchor("span", id));
            j.anchors_kept += 1;
        }
        j.trailing_br += 1;
        1
    } else if is_block(&last.ln) || OBJECTS.contains(&last.ln.as_str()) {
        0
    } else {
        drop_last_br(last, j)
    }
}

fn adapt_images(e: &mut El, ctx: &Ctx, j: &mut Journal) -> usize {
    let mut n = 0;
    let has_img = e.children().any(|c| c.ln == "img");
    let text = if has_img {
        norm(&e.text())
    } else {
        String::new()
    };
    let in_text = !text.is_empty()
        && matches!(
            e.ln.as_str(),
            "p" | "span" | "a" | "b" | "i" | "em" | "strong"
        );
    let mut mark_parent = false;
    for k in &mut e.kids {
        let Node::El(c) = k else { continue };
        if c.ln != "img" {
            n += adapt_images(c, ctx, j);
            continue;
        }
        match ctx
            .dims
            .get(&resolve(ctx.doc, &super::dom::unescape(c.attr("src"))))
        {
            Some(&(w, h)) if (w >= 200 || h >= 200) && !(in_text && w < 600 && h < 600) => {
                if c.add_class("vivlio-illu") {
                    j.images += 1;
                    n += 1;
                }
                mark_parent |= text.is_empty() && matches!(e.ln.as_str(), "p" | "div");
            }
            _ => j.small_images += 1, // icons and inline pictures stay as they are
        }
    }
    if mark_parent && e.add_class("vivlio-bloc-illu") {
        n += 1;
    }
    n
}

fn body_mut(e: &mut El) -> Option<&mut El> {
    if e.ln == "body" {
        return Some(e);
    }
    e.kids.iter_mut().find_map(|k| {
        if let Node::El(c) = k {
            body_mut(c)
        } else {
            None
        }
    })
}

/// Edits the tree in place; returns the number of corrections.
pub fn optimize(root: &mut El, ctx: &Ctx, j: &mut Journal) -> usize {
    let Some(body) = body_mut(root) else { return 0 };
    let mut acc = (0, 0);
    stats(body, ctx.css, &mut acc);
    let systematic = acc.0 >= 8 && acc.1 as f64 >= 0.3 * acc.0 as f64;
    let mut n = clean_blocks(body, ctx.css, systematic, ctx.opts.spaces, j);
    if ctx.opts.trailing_br {
        n += strip_trailing_br(body, j);
    }
    if ctx.has_sheet {
        if ctx.opts.images {
            n += adapt_images(body, ctx, j);
        }
        if ctx.opts.body_margins
            && body
                .classes()
                .iter()
                .any(|c| ctx.css.get(c).is_some_and(css::fixed_margin))
            && body.add_class("vivlio-corps")
        {
            j.margins += 1;
            n += 1;
        }
    }
    n
}
