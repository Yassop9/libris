//! Extension repositories ("dépôts"): validation of the address and of what it serves, as the old manager did.
//! Suwayomi only understands Tachiyomi/Mihon extension indexes (`.apk`); anything else is explained and refused.

/// `https://…/index.min.json`: https, no space or quote, ends with `.json`.
pub fn validate_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    let ok = url.starts_with("https://")
        && url.len() > "https://.json".len()
        && url.len() <= 500
        && url.ends_with(".json")
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\');
    if ok {
        Ok(url.to_string())
    } else {
        Err("Adresse invalide : il faut une adresse https se terminant par .json.".into())
    }
}

/// Refuses, with an explanation, what is not a Tachiyomi/Mihon extension index.
pub fn verify_index(url: &str, content: &[u8]) -> Result<(), String> {
    let json: serde_json::Value = serde_json::from_slice(content).map_err(|_| {
        "Ce lien ne renvoie pas une liste d’extensions (le fichier n’est pas du JSON).".to_string()
    })?;
    let list = json
        .as_array()
        .or_else(|| json.get("sources").and_then(|s| s.as_array()))
        .filter(|l| !l.is_empty())
        .ok_or("Ce fichier ne contient aucune extension.")?;
    let first = list[0]
        .as_object()
        .ok_or("Ce fichier ne contient aucune extension.")?;
    if first.contains_key("apk") {
        return Ok(());
    }
    let text = |k: &str| first.get(k).and_then(|v| v.as_str()).unwrap_or("");
    if text("url").ends_with(".js") || (first.contains_key("site") && first.contains_key("iconUrl"))
    {
        return Err("C’est une liste de plugins LNReader (romans web / light novels, en JavaScript). Suwayomi n’utilise que des extensions Tachiyomi/Mihon (.apk) : ce dépôt ne peut pas y être ajouté.".into());
    }
    if first.contains_key("file")
        || first.contains_key("aix")
        || url.to_lowercase().contains("aidoku")
    {
        return Err(
            "C’est un catalogue Aidoku : il se met dans Rakuyomi, pas dans Suwayomi.".into(),
        );
    }
    Err(
        "Ce fichier n’est pas un dépôt d’extensions Tachiyomi/Mihon (aucun fichier .apk listé)."
            .into(),
    )
}

/// The new list after adding (appended, no duplicate) or removing `url`.
pub fn with_change(repos: &[String], add: bool, url: &str) -> Vec<String> {
    let mut out: Vec<String> = repos
        .iter()
        .filter(|r| r.as_str() != url)
        .cloned()
        .collect();
    if add {
        out.push(url.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_must_be_https_json() {
        assert!(
            validate_url(" https://raw.githubusercontent.com/k/r/repo/index.min.json ").is_ok()
        );
        for bad in [
            "http://x.org/i.json",
            "https://x.org/i.html",
            "https://x.org/a b.json",
            "https://x.org/\".json",
            "ftp://x/i.json",
            ".json",
            "https://.json",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_tachiyomi_indexes_are_accepted() {
        let ok = br#"[{"name":"Tachiyomi: X","pkg":"a.b","apk":"a.apk","lang":"fr"}]"#;
        assert!(verify_index("https://x/i.json", ok).is_ok());
        assert!(verify_index("https://x/i.json", br#"{"sources":[{"apk":"a.apk"}]}"#).is_ok());
        let cases: [(&[u8], &str); 5] = [
            (b"<html>", "pas du JSON"),
            (b"[]", "aucune extension"),
            (
                br#"[{"name":"n","url":"https://p/a.js","site":"s"}]"#,
                "LNReader",
            ),
            (br#"[{"name":"n","file":"a.aix"}]"#, "Aidoku"),
            (br#"[{"name":"n"}]"#, "aucun fichier .apk"),
        ];
        for (body, word) in cases {
            let e = verify_index("https://x/i.json", body).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
    }

    #[test]
    fn list_changes_never_duplicate() {
        let repos = vec!["https://a/i.json".to_string()];
        assert_eq!(with_change(&repos, true, "https://a/i.json"), repos);
        assert_eq!(with_change(&repos, true, "https://b/i.json").len(), 2);
        assert!(with_change(&repos, false, "https://a/i.json").is_empty());
    }
}
