use super::text::{normalize, parse_number};

pub(super) fn compare_volume(left: Option<f64>, right: Option<f64>) -> std::cmp::Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left.total_cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

pub(crate) fn parse_volume_hint(title: &str) -> Option<(Option<String>, f64)> {
    let normalized_title = normalize(title);
    if [
        "horsserie",
        "horssérie",
        "special",
        "spécial",
        "extra",
        "artbook",
        "guide",
    ]
    .iter()
    .any(|marker| normalized_title.contains(marker))
    {
        return None;
    }
    let lower = title.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "chapter", "chapitre", "episode", "volume", "numéro", "numero", "issue", "nº", "n°", "no.",
        "vol.", "tome", "chap.", "ep.", "chap", "vol", "ep", "ch.", "t.", "ch", "t", "v",
    ];
    for (index, _) in lower.match_indices(|character: char| character.is_ascii_alphanumeric()) {
        for marker in MARKERS {
            if !lower[index..].starts_with(marker) {
                continue;
            }
            if index > 0
                && title[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let mut cursor = index + marker.len();
            let rest = &title[cursor..];
            cursor += rest
                .char_indices()
                .take_while(|(_, character)| {
                    character.is_whitespace()
                        || matches!(character, '.' | '#' | ':' | '_' | '-' | '°' | 'º')
                })
                .map(|(_, character)| character.len_utf8())
                .sum::<usize>();
            let Some(end) = numeric_end(&title[cursor..]) else {
                continue;
            };
            let Some(number) = parse_number(&title[cursor..cursor + end]) else {
                continue;
            };
            let series = title[..index]
                .trim_matches(|character: char| {
                    character.is_whitespace()
                        || matches!(
                            character,
                            '-' | '_' | '.' | '#' | ':' | '[' | ']' | '(' | ')'
                        )
                })
                .trim();
            return Some(((!series.is_empty()).then(|| series.to_owned()), number));
        }
    }

    for (index, character) in title.char_indices() {
        if !character.is_ascii_digit()
            || (index > 0
                && title[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric))
        {
            continue;
        }
        let Some(end) = numeric_end(&title[index..]) else {
            continue;
        };
        let after = title[index + end..].trim_start_matches(|character: char| {
            character.is_whitespace() || matches!(character, ']' | ')')
        });
        if !after.is_empty() && !after.starts_with('-') {
            continue;
        }
        let prefix = title[..index]
            .trim_matches(|character: char| {
                character.is_whitespace()
                    || matches!(
                        character,
                        '-' | '_' | '.' | '#' | ':' | '[' | ']' | '(' | ')'
                    )
            })
            .trim();
        if prefix.is_empty() {
            continue;
        }
        if let Some(number) = parse_number(&title[index..index + end]) {
            return Some((Some(prefix.to_owned()), number));
        }
    }
    None
}

pub(super) fn numeric_end(value: &str) -> Option<usize> {
    let mut end = 0;
    let mut decimal = false;
    for (index, character) in value.char_indices() {
        if character.is_ascii_digit() {
            end = index + character.len_utf8();
        } else if matches!(character, '.' | ',') && !decimal && end > 0 {
            decimal = true;
            end = index + character.len_utf8();
        } else {
            break;
        }
    }
    (end > 0 && !matches!(value.as_bytes().get(end.wrapping_sub(1)), Some(b'.' | b',')))
        .then_some(end)
}

pub(super) fn is_generic_folder(value: &str) -> bool {
    matches!(
        normalize(value).as_str(),
        "bibliotheque"
            | "livres"
            | "mangas"
            | "manga"
            | "romans"
            | "documents"
            | "lightnovels"
            | "bdetcomics"
            | "webtoons"
    )
}
