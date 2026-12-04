//! Naming rules ported from the old manager (`propre`, `numero`, `nom_conventionnel`).

use std::cmp::Ordering;

/// Valid FAT32 / macOS name: forbidden characters become spaces.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_matches(|c| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "Sans titre".into()
    } else {
        trimmed.into()
    }
}

/// "12" -> "012", "12.5" -> "012.5", "7,50" -> "007.5"; None if not a plain number.
pub fn normalize_number(raw: &str) -> Option<String> {
    let raw = raw.trim().replace(',', ".");
    let (int, dec) = raw.split_once('.').unwrap_or((raw.as_str(), ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if int.is_empty() || !digits(int) || !digits(dec) || int.len() > 6 || dec.len() > 6 {
        return None;
    }
    let dec = dec.trim_end_matches('0');
    let int: u32 = int.parse().ok()?;
    Some(if dec.is_empty() {
        format!("{int:03}")
    } else {
        format!("{int:03}.{dec}")
    })
}

/// First number following a chapter keyword, else the last number in the name.
pub fn number_from_name(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    for key in ["chapitre", "chapter", "chap", "ch", "episode", "ep", "#"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let after = from + pos + key.len();
            let rest = lower[after..].trim_start_matches(['.', ' ']);
            if let Some(n) = leading_number(rest).and_then(|n| normalize_number(&n)) {
                return Some(n);
            }
            from = after;
        }
    }
    number_tokens(&lower)
        .last()
        .and_then(|n| normalize_number(n))
}

fn leading_number(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let (mut end, mut dot) = (0, false);
    while end < bytes.len() {
        match bytes[end] {
            b'0'..=b'9' => end += 1,
            b'.' | b','
                if !dot && end > 0 && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) =>
            {
                dot = true;
                end += 1;
            }
            _ => break,
        }
    }
    (end > 0).then(|| s[..end].to_string())
}

fn number_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s.as_bytes()[i].is_ascii_digit() {
            let n = leading_number(&s[i..]).unwrap_or_default();
            i += n.len().max(1);
            out.push(n);
        } else {
            i += 1;
        }
    }
    out
}

/// Number of a volume named like `Volume 1`, `Vol. 12`, `Tome 3` or `T03` (as Suwayomi names them).
pub fn volume_number(name: &str) -> Option<String> {
    let lower = name.trim().to_lowercase();
    // "Vol.3 Chapter 25" is a chapter of volume 3, not the volume.
    if ["chap", "ch.", "ch ", "episode"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return None;
    }
    let rest = ["volume", "vol.", "vol", "tome", "t"]
        .iter()
        .find_map(|p| lower.strip_prefix(p))?;
    leading_number(rest.trim_start_matches(['.', ' '])).and_then(|n| normalize_number(&n))
}

/// `Série - Chapitre 012.cbz` or, for a volume, `Série - T012.cbz` (the old manager's names);
/// without a reliable number, the sanitized original name.
pub fn chapter_file_name(
    series: &str,
    number: Option<&str>,
    original: &str,
    volume: bool,
) -> String {
    match number.and_then(normalize_number) {
        Some(n) if volume => format!("{} - T{n}.cbz", sanitize(series)),
        Some(n) => format!("{} - Chapitre {n}.cbz", sanitize(series)),
        None => format!("{}.cbz", sanitize(original.trim_end_matches(".cbz"))),
    }
}

/// "Page 2" before "Page 10"; digit runs compared as numbers.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    while let (Some(ox), Some(oy)) = (x.chars().next(), y.chars().next()) {
        if ox.is_ascii_digit() && oy.is_ascii_digit() {
            let nx = x.find(|c: char| !c.is_ascii_digit()).unwrap_or(x.len());
            let ny = y.find(|c: char| !c.is_ascii_digit()).unwrap_or(y.len());
            let (dx, dy) = (
                x[..nx].trim_start_matches('0'),
                y[..ny].trim_start_matches('0'),
            );
            let ord = dx.len().cmp(&dy.len()).then_with(|| dx.cmp(dy));
            if ord != Ordering::Equal {
                return ord;
            }
            (x, y) = (&x[nx..], &y[ny..]);
        } else {
            if ox != oy {
                return ox.cmp(&oy);
            }
            (x, y) = (&x[ox.len_utf8()..], &y[oy.len_utf8()..]);
        }
    }
    x.len().cmp(&y.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_padded_and_decimals_kept() {
        assert_eq!(normalize_number("12").as_deref(), Some("012"));
        assert_eq!(normalize_number("12.5").as_deref(), Some("012.5"));
        assert_eq!(normalize_number("7,50").as_deref(), Some("007.5"));
        assert_eq!(normalize_number("1.0").as_deref(), Some("001"));
        assert_eq!(normalize_number("abc"), None);
        assert_eq!(normalize_number("-3"), None);
    }

    #[test]
    fn file_name_follows_old_convention() {
        assert_eq!(
            chapter_file_name("Kingdom", Some("12"), "x", false),
            "Kingdom - Chapitre 012.cbz"
        );
        assert_eq!(
            chapter_file_name("Re: Zero?", Some("12.5"), "x", false),
            "Re Zero - Chapitre 012.5.cbz"
        );
        assert_eq!(
            chapter_file_name("A", None, "Bonus: 1.cbz", false),
            "Bonus 1.cbz"
        );
        assert_eq!(
            chapter_file_name("Akane-banashi", Some("1"), "Volume 1", true),
            "Akane-banashi - T001.cbz"
        );
        for (name, n) in [
            ("Volume 1", Some("001")),
            ("Vol. 12", Some("012")),
            ("Tome 3", Some("003")),
            ("T03", Some("003")),
        ] {
            assert_eq!(volume_number(name).as_deref(), n, "{name}");
        }
        for name in [
            "Chapitre 12",
            "Ch. 128",
            "Toto 3",
            "Volume",
            "Vol.3 Chapter 25",
            "Vol. 2 Ch. 9",
        ] {
            assert_eq!(volume_number(name), None, "{name}");
        }
    }

    #[test]
    fn sanitize_strips_forbidden_chars() {
        assert_eq!(sanitize(r#"a/b:c*d?e"f<g>h|i\j"#), "a b c d e f g h i j");
        assert_eq!(sanitize(" .. "), "Sans titre");
    }

    #[test]
    fn number_extracted_from_chapter_names() {
        assert_eq!(number_from_name("Chapter 12").as_deref(), Some("012"));
        assert_eq!(
            number_from_name("Team_Chapter 7.5").as_deref(),
            Some("007.5")
        );
        assert_eq!(
            number_from_name("Chapitre 3 - Le début 2").as_deref(),
            Some("003")
        );
        assert_eq!(number_from_name("Oneshot"), None);
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["p10.jpg", "p2.jpg", "p1.jpg", "p02a.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["p1.jpg", "p2.jpg", "p02a.jpg", "p10.jpg"]);
    }
}
