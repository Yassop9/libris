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
    let mut plugins = fs::read_dir(plugin_dir)?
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
    plugins.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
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
    use super::{list_plugins, lua_description};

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
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn lists_installed_plugins_and_reads_disabled_state_without_writing() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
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
        fs::remove_dir_all(PathBuf::from(root)).unwrap();
    }
}
