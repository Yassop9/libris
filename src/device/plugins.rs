use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct InstalledPlugin {
    pub name: String,
    pub enabled: bool,
    pub repository: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
}

pub fn list_plugins(koreader_root: &Path) -> io::Result<Vec<InstalledPlugin>> {
    let plugin_dir = koreader_root.join("plugins");
    let disabled = disabled_plugins(&koreader_root.join("settings.reader.lua"))?;
    // A KOReader that never had an extension installed has no `plugins` folder yet.
    let entries = match fs::read_dir(plugin_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut plugins = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let is_plugin = entry.file_type().ok()?.is_dir()
                && path.extension().and_then(|ext| ext.to_str()) == Some("koplugin");
            is_plugin.then_some(path)
        })
        .map(|path| {
            let directory_name = path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let metadata = fs::read_to_string(path.join("_meta.lua")).unwrap_or_default();
            let name =
                lua_string_field(&metadata, "name").unwrap_or_else(|| directory_name.to_owned());
            InstalledPlugin {
                version: lua_string_field(&metadata, "version"),
                description: lua_description(&metadata),
                enabled: !disabled.contains(&name),
                repository: lua_string_field(&metadata, "repository")
                    .or_else(|| lua_string_field(&metadata, "url"))
                    .filter(|url| url.starts_with("https://github.com/"))
                    // Verified in the matching plugin's own README on the device.
                    .or_else(|| match name.as_str() {
                        "appearance" => {
                            Some("https://github.com/Euphoriyy/appearance.koplugin".to_owned())
                        }
                        "bookshelf" => {
                            Some("https://github.com/AndyHazz/bookshelf.koplugin".to_owned())
                        }
                        "koassistant" => {
                            Some("https://github.com/zeeyado/koassistant.koplugin".to_owned())
                        }
                        "suwayomi" => Some("https://github.com/LK4D4/suwayomi.koplugin".to_owned()),
                        _ => None,
                    }),
                name,
            }
        })
        .collect::<Vec<_>>();
    plugins.sort_by_key(|plugin| plugin.name.to_lowercase());
    Ok(plugins)
}

fn disabled_plugins(path: &Path) -> io::Result<BTreeSet<String>> {
    let settings = match fs::read_to_string(path) {
        Ok(settings) => settings,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error),
    };
    let Some(start) = settings.find("[\"plugins_disabled\"]") else {
        return Ok(BTreeSet::new());
    };
    let block = &settings[start..];
    let Some(open) = block.find('{') else {
        return Ok(BTreeSet::new());
    };
    let mut names = BTreeSet::new();
    for line in block[open + 1..].lines() {
        if line.trim() == "}," || line.trim() == "}" {
            break;
        }
        if line.contains("= true") {
            if let Some(name) = lua_key(line) {
                names.insert(name);
            }
        }
    }
    Ok(names)
}

/// Enables or disables an installed plugin without uninstalling it, by editing the
/// `plugins_disabled` table of `settings.reader.lua` (backed up first, written atomically).
/// `name` is the plugin's name without the `.koplugin` suffix.
pub fn set_enabled(koreader_root: &Path, name: &str, enabled: bool) -> Result<(), String> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid || !list_plugins(koreader_root).is_ok_and(|all| all.iter().any(|p| p.name == name)) {
        return Err(format!("Extension introuvable : {name}"));
    }
    let file = koreader_root.join("settings.reader.lua");
    let text = fs::read_to_string(&file).map_err(|_| {
        "KOReader n’a pas encore créé ses réglages : ouvre-le une fois sur la liseuse.".to_string()
    })?;
    let mut names = disabled_plugins(&file).map_err(|e| e.to_string())?;
    if enabled == names.contains(name) {
        if enabled {
            names.remove(name);
        } else {
            names.insert(name.to_owned());
        }
    } else {
        return Ok(()); // already in the wanted state
    }
    super::plugin_install::backup_koreader_settings(koreader_root)?;
    let body = |indent: &str| {
        let items: String = names
            .iter()
            .map(|n| format!("{indent}    [\"{n}\"] = true,\n"))
            .collect();
        format!("{{\n{items}{indent}}}")
    };
    let updated = match text.find("[\"plugins_disabled\"]") {
        Some(start) => {
            let open = text[start..]
                .find('{')
                .map(|i| start + i)
                .ok_or("Réglages KOReader illisibles.")?;
            let mut depth = 0;
            let close = text[open..]
                .char_indices()
                .find_map(|(i, c)| {
                    depth += i32::from(c == '{') - i32::from(c == '}');
                    (depth == 0).then_some(open + i)
                })
                .ok_or("Réglages KOReader illisibles.")?;
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let indent = &text[line_start..start];
            format!("{}{}{}", &text[..open], body(indent), &text[close + 1..])
        }
        None => {
            let at = text.find('{').ok_or("Réglages KOReader illisibles.")? + 1;
            format!(
                "{}\n    [\"plugins_disabled\"] = {},{}",
                &text[..at],
                body("    "),
                &text[at..]
            )
        }
    };
    let tmp = file.with_extension("lua.tmp");
    fs::write(&tmp, updated).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())
}

fn lua_key(line: &str) -> Option<String> {
    let first = line.find("[\"")? + 2;
    let end = line[first..].find("\"]")? + first;
    Some(line[first..end].to_owned())
}

pub(super) fn lua_string_field(source: &str, field: &str) -> Option<String> {
    source.split([',', '\n']).find_map(|line| {
        let line = line.trim().trim_start_matches('{').trim();
        let rest = line.strip_prefix(field)?.trim_start();
        let value = rest.strip_prefix('=')?.trim_start();
        let quote = value.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let end = value[1..].find(quote)? + 1;
        Some(value[1..end].to_owned())
    })
}

/// Reads `description = "..."`, `_("...")` or `_([[...]])`, possibly spanning lines.
fn lua_description(source: &str) -> Option<String> {
    let mut from = 0;
    let rest = loop {
        let at = from + source[from..].find("description")?;
        from = at + "description".len();
        if let Some(rest) = source[from..].trim_start().strip_prefix('=') {
            break rest.trim_start();
        }
    };
    let rest = match rest.strip_prefix("_(") {
        Some(inner) => inner.trim_start(),
        None => rest,
    };
    let text = if let Some(body) = rest.strip_prefix("[[") {
        &body[..body.find("]]")?]
    } else {
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let body = &rest[1..];
        let mut end = None;
        let mut escaped = false;
        for (index, ch) in body.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == quote {
                end = Some(index);
                break;
            }
        }
        &body[..end?]
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::{list_plugins, lua_description, set_enabled};

    #[test]
    fn koreader_without_plugins_folder_lists_nothing() {
        let dir = std::env::temp_dir().join(format!("libris-no-plugins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(list_plugins(&dir).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_version_and_descriptions() {
        let multi =
            "return {\n version = \"1.4.0\",\n description = _(\n [[Customize\n  looks.]]),\n}";
        assert_eq!(lua_description(multi).as_deref(), Some("Customize looks."));
        assert_eq!(
            lua_description("description = _(\"Dim it.\"),").as_deref(),
            Some("Dim it.")
        );
        assert_eq!(lua_description("fullname = _(\"x\")"), None);
    }

    use std::fs;

    #[test]
    fn lists_installed_plugins_and_reads_disabled_state_without_writing() {
        let nonce = crate::store::new_id();
        let root = std::env::temp_dir().join(format!("libris-plugins-{nonce}"));
        fs::create_dir_all(root.join("plugins/reader.koplugin")).unwrap();
        fs::create_dir_all(root.join("plugins/external.koplugin")).unwrap();
        fs::write(
            root.join("plugins/reader.koplugin/_meta.lua"),
            "return { name = \"reader\", repository = \"https://github.com/example/reader\" }",
        )
        .unwrap();
        fs::write(
            root.join("settings.reader.lua"),
            "[\"plugins_disabled\"] = { [\"external\"] = true, },",
        )
        .unwrap();
        let original = fs::read(root.join("settings.reader.lua")).unwrap();

        let plugins = list_plugins(&root).unwrap();

        assert_eq!(plugins.len(), 2);
        assert!(
            plugins
                .iter()
                .find(|plugin| plugin.name == "reader")
                .unwrap()
                .enabled
        );
        assert!(
            !plugins
                .iter()
                .find(|plugin| plugin.name == "external")
                .unwrap()
                .enabled
        );
        assert_eq!(
            plugins
                .iter()
                .find(|plugin| plugin.name == "reader")
                .unwrap()
                .repository
                .as_deref(),
            Some("https://github.com/example/reader")
        );
        assert_eq!(
            fs::read(root.join("settings.reader.lua")).unwrap(),
            original
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn plugins_can_be_disabled_and_enabled_without_uninstalling() {
        let device = crate::store::test_dir("plugin-toggle");
        let root = device.join("applications/koreader");
        for n in ["a", "b"] {
            fs::create_dir_all(root.join(format!("plugins/{n}.koplugin"))).unwrap();
        }
        let file = root.join("settings.reader.lua");
        fs::write(&file, "return {\n    [\"other\"] = 1,\n}\n").unwrap();
        set_enabled(&root, "a", false).unwrap();
        set_enabled(&root, "b", false).unwrap();
        let state = |n: &str| {
            list_plugins(&root)
                .unwrap()
                .into_iter()
                .find(|p| p.name == n)
                .unwrap()
                .enabled
        };
        assert!(!state("a") && !state("b"));
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains("[\"other\"] = 1"));
        set_enabled(&root, "a", true).unwrap();
        assert!(state("a") && !state("b"));
        set_enabled(&root, "a", true).unwrap(); // no-op
        assert!(
            root.join("plugins/a.koplugin").is_dir(),
            "jamais désinstallé"
        );
        // The settings were saved before the first change.
        assert!(
            fs::read_dir(device.join("Libris/reglages-koreader-sauvegarde"))
                .unwrap()
                .count()
                >= 1
        );
        assert!(set_enabled(&root, "../x", false).is_err());
        assert!(set_enabled(&root, "absent", false).is_err());
        fs::remove_dir_all(device).unwrap();
    }
}
