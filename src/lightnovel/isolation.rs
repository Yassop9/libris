//! Windows isolation helpers that need no Windows API, so they are unit-tested on every system.
//! Approach taken from the old manager's `isolation_windows.py`: AppContainer (Internet-client capability only:
//! no loopback, no private network, no personal files) plus a Job Object (one process, capped memory, forced stop).
#![cfg_attr(not(windows), allow(dead_code))]

use std::ffi::OsString;
use std::path::Path;

/// Memory cap per process (the JS heap itself is capped lower by `NODE_OPTIONS`).
pub const MEMORY_LIMIT: usize = 512 * 1024 * 1024;

/// One argument quoted for `CreateProcessW` (the MSVCRT / CommandLineToArgvW rules Node follows).
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

pub fn command_line(args: &[String]) -> String {
    args.iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The only variables the child gets: what Windows and Node need to start, never tokens or user settings
/// beyond them. `TEMP`/`TMP` point at the writable work folder.
pub fn restricted_env(
    get: &dyn Fn(&str) -> Option<OsString>,
    work_dir: &Path,
    engine_dir: &Path,
) -> Vec<(String, OsString)> {
    const KEEP: [&str; 12] = [
        "SystemRoot",
        "SystemDrive",
        "windir",
        "ComSpec",
        "PATHEXT",
        "OS",
        "PROCESSOR_ARCHITECTURE",
        "NUMBER_OF_PROCESSORS",
        "ProgramFiles",
        "ProgramData",
        "USERPROFILE",
        "LOCALAPPDATA",
    ];
    let mut env: Vec<(String, OsString)> = KEEP
        .iter()
        .filter_map(|k| get(k).map(|v| ((*k).to_string(), v)))
        .collect();
    if let Some(root) = get("SystemRoot") {
        let mut path = OsString::from(&root);
        path.push("\\System32;");
        path.push(&root);
        env.push(("PATH".into(), path));
    }
    env.push(("TEMP".into(), work_dir.as_os_str().to_owned()));
    env.push(("TMP".into(), work_dir.as_os_str().to_owned()));
    env.push(("NODE_OPTIONS".into(), "--max-old-space-size=256".into()));
    env.push((
        "NODE_EXTRA_CA_CERTS".into(),
        engine_dir.join("certs/intermediaires.pem").into_os_string(),
    ));
    env
}

/// The `CreateProcessW` environment block: `K=V\0K=V\0\0`, UTF-16.
pub fn env_block(env: &[(String, OsString)]) -> Vec<u16> {
    let mut block = Vec::new();
    for (k, v) in env {
        block.extend(k.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(wide(v));
        block.push(0);
    }
    block.push(0);
    if env.is_empty() {
        block.push(0);
    }
    block
}

/// `OsStr` to UTF-16; the non-Windows branch only exists so the builder is unit-tested everywhere.
pub fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().collect()
    }
    #[cfg(not(windows))]
    {
        s.to_string_lossy().encode_utf16().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_follows_the_windows_rules() {
        assert_eq!(quote_arg("engine.js"), "engine.js");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg(r#"{"q":"x y"}"#), r#""{\"q\":\"x y\"}""#);
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote_arg(r#"a\"b"#), r#""a\\\"b""#);
    }

    #[test]
    fn environment_is_a_short_whitelist() {
        let get = |k: &str| match k {
            "SystemRoot" => Some(OsString::from(r"C:\Windows")),
            "GITHUB_TOKEN" | "NODE_OPTIONS" => Some(OsString::from("secret")),
            _ => None,
        };
        let env = restricted_env(&get, Path::new(r"C:\w"), Path::new(r"C:\e"));
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"SystemRoot") && keys.contains(&"PATH"));
        assert!(!keys.contains(&"GITHUB_TOKEN"));
        let node_options = env.iter().find(|(k, _)| k == "NODE_OPTIONS").unwrap();
        assert_eq!(node_options.1, "--max-old-space-size=256");
        let block = env_block(&[("A".into(), "b".into())]);
        assert_eq!(String::from_utf16_lossy(&block), "A=b\0\0");
    }
}
