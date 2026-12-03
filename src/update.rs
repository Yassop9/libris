//! "Is there a newer Libris?" — compares this version with the latest public GitHub release.
//! Only ever runs on a user's click, only reads, and never downloads or installs anything:
//! the answer carries a link the user opens themselves.
use serde::Serialize;
use serde_json::Value;

const RELEASE_API: &str = "https://api.github.com/repos/Yassop9/libris/releases/latest";
const RELEASE_PAGE_PREFIX: &str = "https://github.com/Yassop9/libris/";

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    UpToDate {
        current: String,
    },
    Available {
        current: String,
        latest: String,
        url: String,
    },
    /// No public release yet (the repository may still be private), or the network failed.
    Unavailable {
        current: String,
        reason: String,
    },
}

/// `major.minor.patch` with an optional `-pre` suffix; a leading `v` is ignored.
fn parse(version: &str) -> Option<((u64, u64, u64), bool)> {
    let v = version.trim().trim_start_matches('v');
    let (core, pre) = match v.split_once(['-', '+']) {
        Some((core, rest)) => (core, v.contains('-') && !rest.is_empty()),
        None => (v, false),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let triple = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some((triple, pre))
}

/// True when `latest` is strictly newer than `current`; a pre-release sorts before its release.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some((l, l_pre)), Some((c, c_pre))) => (l, !l_pre) > (c, !c_pre),
        _ => false,
    }
}

/// `fetch` receives the API URL and returns the response body; injected so tests never go online.
pub fn check(current: &str, fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Outcome {
    let unavailable = |reason: &str| Outcome::Unavailable {
        current: current.to_owned(),
        reason: reason.to_owned(),
    };
    let body = match fetch(RELEASE_API) {
        Ok(body) => body,
        // GitHub answers 404 for a private repository or one without a release.
        Err(error) if error.contains("404") => {
            return unavailable("Aucune version publique n’est disponible pour l’instant.")
        }
        Err(error) => return unavailable(&format!("Vérification impossible ({error}).")),
    };
    let Ok(release) = serde_json::from_slice::<Value>(&body) else {
        return unavailable("Réponse illisible.");
    };
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return unavailable("Aucune version stable n’est publiée.");
    }
    let Some(tag) = release["tag_name"].as_str().filter(|t| parse(t).is_some()) else {
        return unavailable("Réponse inattendue.");
    };
    if !is_newer(tag, current) {
        return Outcome::UpToDate {
            current: current.to_owned(),
        };
    }
    // Only a link on the project's own page is passed on.
    let url = release["html_url"]
        .as_str()
        .filter(|u| {
            u.starts_with(RELEASE_PAGE_PREFIX) && !u.chars().any(|c| c.is_control() || c == ' ')
        })
        .unwrap_or(&format!("{RELEASE_PAGE_PREFIX}releases/latest"))
        .to_owned();
    Outcome::Available {
        current: current.to_owned(),
        latest: tag.trim_start_matches('v').to_owned(),
        url,
    }
}

/// The real transport: the connectors' hardened HTTPS client (public hosts only, pinned DNS).
pub fn fetch_online(url: &str) -> Result<Vec<u8>, String> {
    crate::connectors::http::get(url, 256 * 1024, 15, "application/vnd.github+json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(json: &str) -> impl Fn(&str) -> Result<Vec<u8>, String> + '_ {
        move |url| {
            assert_eq!(url, RELEASE_API);
            Ok(json.as_bytes().to_vec())
        }
    }

    #[test]
    fn versions_are_compared_numerically() {
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(is_newer("0.2.0", "0.2.0-beta"));
        assert!(!is_newer("0.2.0-beta", "0.2.0"));
        assert!(!is_newer("n’importe quoi", "0.1.0"));
    }

    #[test]
    fn newer_release_is_reported_with_its_project_link() {
        let json = r#"{"tag_name":"v0.3.0","html_url":"https://github.com/Yassop9/libris/releases/tag/v0.3.0"}"#;
        assert_eq!(
            check("0.1.0", &answer(json)),
            Outcome::Available {
                current: "0.1.0".into(),
                latest: "0.3.0".into(),
                url: "https://github.com/Yassop9/libris/releases/tag/v0.3.0".into()
            }
        );
    }

    #[test]
    fn foreign_links_are_replaced_by_the_project_page() {
        let json = r#"{"tag_name":"v0.3.0","html_url":"https://evil.example/x"}"#;
        match check("0.1.0", &answer(json)) {
            Outcome::Available { url, .. } => assert!(url.starts_with(RELEASE_PAGE_PREFIX)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn same_or_older_release_is_up_to_date() {
        let json = r#"{"tag_name":"v0.1.0","html_url":"https://github.com/Yassop9/libris/x"}"#;
        assert_eq!(
            check("0.1.0", &answer(json)),
            Outcome::UpToDate {
                current: "0.1.0".into()
            }
        );
    }

    #[test]
    fn private_repository_or_network_failure_is_a_clean_unavailable() {
        let private = check("0.1.0", &|_| Err("le site a répondu 404".into()));
        assert!(
            matches!(&private, Outcome::Unavailable { reason, .. } if reason.contains("publique"))
        );
        let offline = check("0.1.0", &|_| Err("nom de site introuvable".into()));
        assert!(matches!(offline, Outcome::Unavailable { .. }));
        assert!(matches!(
            check("0.1.0", &answer("pas du json")),
            Outcome::Unavailable { .. }
        ));
        let draft = r#"{"tag_name":"v9.0.0","draft":true}"#;
        assert!(matches!(
            check("0.1.0", &answer(draft)),
            Outcome::Unavailable { .. }
        ));
        assert!(matches!(
            check("0.1.0", &answer(r#"{"tag_name":"latest"}"#)),
            Outcome::Unavailable { .. }
        ));
    }
}
