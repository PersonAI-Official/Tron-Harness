use std::path::Path;

/// Read a package README for display without re-verifying the entire payload.
///
/// Locale-specific files (`README.zh-CN.md`, `README.zh.md`) win over the base
/// `README.md`, so an imported package follows the requested interface language
/// when its provider ships translated documentation.
///
/// The package directory is canonicalized so a symlinked README or package path
/// cannot escape the installed version.
pub(super) fn installed_readme(path: &Path, locale: &str) -> Result<Option<String>, String> {
    let package = crate::shared::path::canonicalize(path).map_err(|error| error.to_string())?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&package).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            names.push(name.to_owned());
        }
    }
    // Keep selection deterministic on case-sensitive filesystems.
    names.sort();
    let Some(name) = readme_candidate_names(locale).iter().find_map(|candidate| {
        names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(candidate))
    }) else {
        return Ok(None);
    };
    let name = name.as_str();
    let file =
        crate::shared::path::canonicalize(package.join(name)).map_err(|error| error.to_string())?;
    if !file.starts_with(&package) {
        return Err("capability README escapes its package".into());
    }
    let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
    let content =
        String::from_utf8(bytes).map_err(|error| format!("Invalid UTF-8 in {name}: {error}"))?;
    let content = content.trim_start_matches('\u{feff}');
    Ok((!content.trim().is_empty()).then(|| content.to_owned()))
}

/// Validate a single-segment README filename such as `README.md` or `README.zh-CN.md`.
pub(super) fn is_safe_readme_file(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.starts_with('.')
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.starts_with("readme") && lower.ends_with(".md")
}

/// Read a specific sibling README file from an installed pack directory.
///
/// The package directory and target file are canonicalized so a symlinked file
/// cannot escape the installed version.
pub(super) fn installed_readme_file(
    path: &Path,
    file_name: &str,
) -> Result<Option<String>, String> {
    if !is_safe_readme_file(file_name) {
        return Err("invalid README filename".into());
    }
    let package = crate::shared::path::canonicalize(path).map_err(|error| error.to_string())?;
    let mut matched = None;
    for entry in std::fs::read_dir(&package).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
            && name.eq_ignore_ascii_case(file_name.trim())
        {
            matched = Some(name.to_owned());
            break;
        }
    }
    let Some(name) = matched else {
        return Ok(None);
    };
    let file = crate::shared::path::canonicalize(package.join(&name))
        .map_err(|error| error.to_string())?;
    if !file.starts_with(&package) {
        return Err("capability README escapes its package".into());
    }
    let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
    let content =
        String::from_utf8(bytes).map_err(|error| format!("Invalid UTF-8 in {name}: {error}"))?;
    let content = content.trim_start_matches('\u{feff}');
    Ok((!content.trim().is_empty()).then(|| content.to_owned()))
}

fn readme_candidate_names(locale: &str) -> Vec<String> {
    let locale = locale.trim().to_ascii_lowercase();
    let mut candidates = Vec::new();
    if !locale.is_empty() {
        candidates.push(format!("readme.{locale}.md"));
        if let Some((language, _)) = locale.split_once('-') {
            candidates.push(format!("readme.{language}.md"));
        }
    }
    candidates.push("readme.md".into());
    candidates
}

/// Longest card description taken from a README paragraph.
const SUMMARY_MAX_CHARS: usize = 200;
/// Paragraphs shorter than this are badges, language switches or navigation,
/// not a description.
const SUMMARY_MIN_CHARS: usize = 40;

/// First descriptive paragraph of an installed package README, as plain text.
///
/// Hosts show this on catalog cards when the pack manifest carries no
/// `description`. Headings, badges, HTML, tables, code blocks and front
/// matter are skipped; the first paragraph that reads like prose wins.
pub(super) fn installed_summary(path: &Path, locale: &str) -> Option<String> {
    let markdown = installed_readme(path, locale).ok()??;
    summary_from_markdown(&markdown)
}

fn summary_from_markdown(markdown: &str) -> Option<String> {
    let mut paragraph: Vec<&str> = Vec::new();
    let mut in_code = false;
    let mut in_comment = false;
    let mut in_front_matter = false;
    for (index, raw) in markdown.lines().enumerate() {
        let line = raw.trim();
        if index == 0 && line == "---" {
            in_front_matter = true;
            continue;
        }
        if in_front_matter {
            if line == "---" {
                in_front_matter = false;
            }
            continue;
        }
        if in_comment {
            if line.contains("-->") {
                in_comment = false;
            }
            continue;
        }
        if line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        let skipped = line.is_empty()
            || line.starts_with('#')
            || line.starts_with('<')
            || line.starts_with('|')
            || line.starts_with("[!")
            || line.starts_with("]: ")
            || line.starts_with("```")
            || line == "---"
            || line == "***";
        if skipped {
            if let Some(summary) = finish_summary(&paragraph) {
                return Some(summary);
            }
            paragraph.clear();
            continue;
        }
        paragraph.push(line);
    }
    finish_summary(&paragraph)
}

/// Plain text for a paragraph, or `None` when it is too short to be a
/// description.
fn finish_summary(paragraph: &[&str]) -> Option<String> {
    let joined = paragraph.join(" ");
    let text = strip_inline_markdown(&joined);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() < SUMMARY_MIN_CHARS {
        return None;
    }
    Some(truncate_chars(&text, SUMMARY_MAX_CHARS))
}

fn strip_inline_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find(']') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let label = &rest[start + 1..start + end];
        let after = &rest[start + end + 1..];
        out.push_str(label);
        // Drop the `(url)` part of a link; keep anything else.
        if let Some(url) = after.strip_prefix('(') {
            rest = url.split_once(')').map(|(_, tail)| tail).unwrap_or(after);
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut = text
        .char_indices()
        .map(|(index, _)| index)
        .nth(max)
        .unwrap_or(text.len());
    // Prefer a word boundary so a card never ends mid-word.
    if let Some(space) = text[..cut].rfind(' ') {
        cut = space;
    }
    format!("{}…", &text[..cut])
}
