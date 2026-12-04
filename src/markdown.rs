//! A deliberately small Markdown renderer for the in-app help: headings, paragraphs, lists,
//! quotes, code, rules, simple tables, `**bold**`, `*italic*`, `` `code` ``, links and images.
//! Everything is HTML-escaped first; raw HTML in the source is shown as text, never run.
//! Links: `http(s)` open in a new tab, `*.md` open another help page, anything else is plain
//! text. Images must be relative image files, served confined by `/api/docs/file`.

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A relative path with no `..`, no scheme, no drive and no backslash.
pub fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

pub fn is_image(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|e| lower.ends_with(e))
}

fn link(label_html: &str, target: &str) -> String {
    let target = target.trim();
    if target.starts_with("https://") || target.starts_with("http://") {
        let ok = !target.chars().any(|c| c.is_control() || c.is_whitespace());
        if ok {
            return format!(
                "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{label_html}</a>",
                escape(target)
            );
        }
    }
    let file = target.split('#').next().unwrap_or("");
    if file.to_ascii_lowercase().ends_with(".md") && safe_relative(file) {
        return format!(
            "<a href=\"#help\" data-doc=\"{}\">{label_html}</a>",
            escape(file)
        );
    }
    label_html.to_owned()
}

fn image(alt: &str, target: &str) -> String {
    let target = target.trim();
    if safe_relative(target) && is_image(target) {
        format!(
            "<img src=\"/api/docs/file?name={}\" alt=\"{}\" loading=\"lazy\">",
            percent_encode(target),
            escape(alt)
        )
    } else {
        escape(alt)
    }
}

/// Finds `](target)` starting at `from` (index of `]`); returns (target, index after `)`).
fn link_target(chars: &[char], close: usize) -> Option<(String, usize)> {
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = chars[close + 2..].iter().position(|c| *c == ')')? + close + 2;
    Some((chars[close + 2..end].iter().collect(), end + 1))
}

fn inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // `code`
        if c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|x| *x == '`') {
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                out.push_str(&format!("<code>{}</code>", escape(&code)));
                i += end + 2;
                continue;
            }
        }
        // ![alt](src) and [label](target)
        let bang = c == '!' && chars.get(i + 1) == Some(&'[');
        if c == '[' || bang {
            let open = if bang { i + 1 } else { i };
            if let Some(rel) = chars[open + 1..].iter().position(|x| *x == ']') {
                let close = open + 1 + rel;
                if let Some((target, next)) = link_target(&chars, close) {
                    let label: String = chars[open + 1..close].iter().collect();
                    out.push_str(&if bang {
                        image(&label, &target)
                    } else {
                        link(&inline(&label), &target)
                    });
                    i = next;
                    continue;
                }
            }
        }
        // **bold** and *italic*
        if c == '*' {
            let double = chars.get(i + 1) == Some(&'*');
            let (len, tag) = if double { (2, "strong") } else { (1, "em") };
            let marker: Vec<char> = vec!['*'; len];
            let start = i + len;
            let end = (start..chars.len().saturating_sub(len - 1))
                .find(|&k| chars[k..].starts_with(&marker));
            if let Some(end) = end.filter(|&e| e > start) {
                let inner: String = chars[start..end].iter().collect();
                out.push_str(&format!("<{tag}>{}</{tag}>", inline(&inner)));
                i = end + len;
                continue;
            }
        }
        out.push_str(&escape(&c.to_string()));
        i += 1;
    }
    out
}

fn table_cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn list_item(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some((false, rest));
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    (digits > 0 && t[digits..].starts_with(". ")).then(|| (true, &t[digits + 2..]))
}

pub fn render(markdown: &str) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut html = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
        } else if trimmed.starts_with("<!--") {
            // comment (help category): skipped, possibly over several lines
            while i < lines.len() && !lines[i].contains("-->") {
                i += 1;
            }
            i += 1;
        } else if trimmed.starts_with("```") {
            let mut code = String::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            i += 1;
            html.push_str(&format!("<pre><code>{}</code></pre>", escape(&code)));
        } else if let Some(level) = (1..=4)
            .rev()
            .find(|n| trimmed.starts_with(&format!("{} ", "#".repeat(*n))))
        {
            html.push_str(&format!(
                "<h{level}>{}</h{level}>",
                inline(trimmed[level + 1..].trim())
            ));
            i += 1;
        } else if trimmed == "---" || trimmed == "***" {
            html.push_str("<hr>");
            i += 1;
        } else if trimmed.starts_with('>') {
            let mut quote = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('>') {
                quote.push(lines[i].trim().trim_start_matches('>').trim());
                i += 1;
            }
            html.push_str(&format!(
                "<blockquote>{}</blockquote>",
                inline(&quote.join(" "))
            ));
        } else if trimmed.starts_with('|') && lines.get(i + 1).is_some_and(|l| is_table_rule(l)) {
            html.push_str("<table><thead><tr>");
            for cell in table_cells(trimmed) {
                html.push_str(&format!("<th>{}</th>", inline(cell)));
            }
            html.push_str("</tr></thead><tbody>");
            i += 2;
            while i < lines.len() && lines[i].trim().starts_with('|') {
                html.push_str("<tr>");
                for cell in table_cells(lines[i]) {
                    html.push_str(&format!("<td>{}</td>", inline(cell)));
                }
                html.push_str("</tr>");
                i += 1;
            }
            html.push_str("</tbody></table>");
        } else if let Some((ordered, _)) = list_item(line) {
            let tag = if ordered { "ol" } else { "ul" };
            html.push_str(&format!("<{tag}>"));
            while i < lines.len() {
                match list_item(lines[i]) {
                    Some((o, text)) if o == ordered => {
                        let mut item = text.trim().to_owned();
                        i += 1;
                        // an indented, non-item line continues the item
                        while i < lines.len()
                            && lines[i].starts_with("  ")
                            && !lines[i].trim().is_empty()
                            && list_item(lines[i]).is_none()
                        {
                            item.push(' ');
                            item.push_str(lines[i].trim());
                            i += 1;
                        }
                        html.push_str(&format!("<li>{}</li>", inline(&item)));
                    }
                    _ => break,
                }
            }
            html.push_str(&format!("</{tag}>"));
        } else {
            let mut paragraph = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if t.is_empty()
                    || t.starts_with(['#', '>', '|'])
                    || t.starts_with("```")
                    || list_item(lines[i]).is_some()
                {
                    break;
                }
                paragraph.push(t);
                i += 1;
            }
            if paragraph.is_empty() {
                // a line none of the rules consumed: never loop forever
                paragraph.push(trimmed);
                i += 1;
            }
            html.push_str(&format!("<p>{}</p>", inline(&paragraph.join(" "))));
        }
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_html_and_scripts_are_shown_as_text() {
        let html = render(
            "# Titre <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n**<b>x</b>**",
        );
        assert!(!html.contains("<script") && !html.contains("<img src=x") && !html.contains("<b>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn dangerous_link_targets_become_plain_text() {
        for target in [
            "javascript:void",
            "data:text/html,x",
            "//evil.example",
            "../secret.md",
            "/etc/passwd.md",
            "C:\\x.md",
            "page.txt",
        ] {
            let html = render(&format!("[clic]({target})"));
            assert_eq!(html, "<p>clic</p>", "{target}");
        }
        let ok = render("[site](https://example.com/a?b=1&c=2) [suite](DEPANNAGE.md#port)");
        assert!(ok.contains(
            r#"href="https://example.com/a?b=1&amp;c=2" target="_blank" rel="noopener noreferrer""#
        ));
        assert!(ok.contains(r##"<a href="#help" data-doc="DEPANNAGE.md">suite</a>"##));
    }

    #[test]
    fn images_are_relative_image_files_only() {
        assert!(render("![ok](img/a b.png)").contains("/api/docs/file?name=img/a%20b.png"));
        for bad in [
            "https://evil/x.png",
            "../x.png",
            "/x.png",
            "x.svg",
            "x.html",
        ] {
            assert!(!render(&format!("![alt]({bad})")).contains("<img"), "{bad}");
        }
    }

    #[test]
    fn blocks_render() {
        let md = "## Étapes\n\n1. un\n2. deux\n\n- a\n- b `c<d`\n\n> note\n\n| A | B |\n|---|---|\n| 1 | *2* |\n\n```\nlet x = <1>;\n```\n\n---\n";
        let html = render(md);
        for expected in [
            "<h2>Étapes</h2>",
            "<ol><li>un</li><li>deux</li></ol>",
            "<code>c&lt;d</code>",
            "<blockquote>note</blockquote>",
            "<th>A</th>",
            "<td><em>2</em></td>",
            "<pre><code>let x = &lt;1&gt;;\n</code></pre>",
            "<hr>",
        ] {
            assert!(html.contains(expected), "{expected} dans {html}");
        }
    }

    #[test]
    fn category_comment_is_not_rendered_and_odd_input_terminates() {
        assert_eq!(render("<!-- catégorie : Aide -->\n# T"), "<h1>T</h1>");
        let _ = render("*\n**\n[\n](\n![\n`\n|\n#\n>\n-");
    }

    #[test]
    fn every_shipped_doc_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            // docs/ also holds the README screenshots (docs/images).
            if entry.path().extension().is_none_or(|ext| ext != "md") {
                continue;
            }
            let text = std::fs::read_to_string(entry.path()).unwrap();
            assert!(!render(&text).contains("<script"));
        }
    }
}
