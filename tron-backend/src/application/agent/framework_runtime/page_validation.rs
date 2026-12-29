//! Validate the supported static document format before installation.
use scraper::{Html, Selector};
use std::collections::BTreeMap;
use std::sync::LazyLock;

static IMPORT_SCAN_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"\bimport\s*(?:\(|[{'"*])|\bexport\s|(?i:</script)"#)
        .expect("import scan regex is a valid literal")
});
fn reference<'a>(
    files: &'a BTreeMap<String, Vec<u8>>,
    from: &str,
    value: &str,
) -> Result<(String, &'a [u8]), String> {
    if value.is_empty() || value.starts_with('/') || value.contains([':', '?', '#', '%', '\\']) {
        return Err(format!("unsupported page resource: {value}"));
    }
    let base =
        reqwest::Url::parse(&format!("https://pack.invalid/{from}")).map_err(|e| e.to_string())?;
    let name = base
        .join(value)
        .map_err(|e| e.to_string())?
        .path()
        .trim_start_matches('/')
        .to_owned();
    files
        .get(&name)
        .map(|bytes| (name, bytes.as_slice()))
        .ok_or_else(|| format!("missing page resource: {value}"))
}
/// Decode CSS backslash escapes before scanning for forbidden constructs.
/// Without this, `@\69mport` (or `u\72l(...)`) bypasses the literal checks
/// even though the browser decodes it to `@import` (or `url(...)`).
fn decode_css_escapes(value: &str) -> String {
    let mut decoded = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        // A CSS escape is either up to six hex digits (plus one optional
        // whitespace terminator) or any single non-newline character.
        let mut hex = String::new();
        while hex.len() < 6 {
            let Some(next) = chars.peek().copied() else {
                break;
            };
            if !next.is_ascii_hexdigit() {
                break;
            }
            hex.push(next);
            chars.next();
        }
        if hex.is_empty() {
            let Some(next) = chars.next() else { break };
            if matches!(next, '\n' | '\r' | '\u{000C}') {
                continue;
            }
            decoded.push(next);
        } else {
            if let Some(next) = chars.peek().copied()
                && matches!(next, ' ' | '\t' | '\n' | '\r' | '\u{000C}') {
                    chars.next();
                }
            let code = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
            decoded.push(
                char::from_u32(code)
                    .filter(|ch| *ch != '\0')
                    .unwrap_or('\u{FFFD}'),
            );
        }
    }
    decoded
}

fn css(files: &BTreeMap<String, Vec<u8>>, from: &str, value: &str) -> Result<(), String> {
    // Inspect the escape-decoded form so obfuscated `@import` /
    // `image-set(` / `url(` constructs cannot slip through.
    let normalized = decode_css_escapes(value);
    let lowercase = normalized.to_ascii_lowercase();
    if lowercase.contains("@import") || lowercase.contains("</style") {
        return Err("CSS imports are unsupported".into());
    }
    let image_set =
        regex::Regex::new(r"(?i)(?:-webkit-)?image-set\s*\(").map_err(|e| e.to_string())?;
    if image_set.is_match(&normalized) {
        return Err("CSS image-set() is unsupported".into());
    }
    let urls = regex::Regex::new(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))\s*\)"#)
        .map_err(|e| e.to_string())?;
    for capture in urls.captures_iter(&normalized) {
        let value = capture
            .get(1)
            .or_else(|| capture.get(2))
            .or_else(|| capture.get(3))
            .map(|capture| capture.as_str().trim())
            .unwrap_or_default();
        // In-document SVG paint/filter references (for example `url(#blur)`)
        // do not address an external file and must not fail validation.
        if value.starts_with('#') {
            continue;
        }
        reference(files, from, value)?;
    }
    Ok(())
}
pub(super) fn validate(files: &BTreeMap<String, Vec<u8>>, entry: &str) -> Result<(), String> {
    let source = std::str::from_utf8(files.get(entry).ok_or("missing page entry")?)
        .map_err(|e| e.to_string())?;
    let document = Html::parse_document(source);
    let mut scripts = 0;
    for element in document.select(&Selector::parse("*").map_err(|e| e.to_string())?) {
        let tag = element.value().name();
        // Plain `<form>` elements without submission attributes are allowed so
        // iframe pages can implement JS `onSubmit` handlers (React preventDefault
        // etc.). The sandbox CSP keeps `form-action 'none'`, and any native
        // submission target/method is rejected below.
        if matches!(
            tag,
            "base" | "iframe" | "frame" | "object" | "embed" | "audio" | "video" | "source"
        ) || (tag == "meta" && element.value().attr("http-equiv").is_some())
        {
            return Err(format!("unsupported page element: {tag}"));
        }
        for (name, value) in element.value().attrs() {
            if name.starts_with("on")
                || matches!(
                    name,
                    "srcdoc"
                        | "srcset"
                        | "action"
                        | "formaction"
                        | "method"
                        | "ping"
                        | "background"
                        | "enctype"
                        | "formenctype"
                        | "target"
                        | "formtarget"
                        | "formmethod"
                        | "xlink:href"
                )
            {
                return Err(format!("unsupported page attribute: {name}"));
            }
            if name == "href" && tag != "link" && !value.starts_with('#') {
                // `attrs()` exposes only the local name, so SVG `xlink:href`
                // (and any other namespaced href) also arrives here as `href`;
                // `Element::attr("href")` would miss it because it matches the
                // empty namespace. Restrict every non-stylesheet href to an
                // in-page anchor (`<link rel=stylesheet>` is resolved below).
                return Err("only in-page links are supported".into());
            }
            if name == "style" {
                css(files, entry, value)?;
            }
        }
        if tag == "script" {
            scripts += 1;
            if element
                .value()
                .attr("src")
                .is_some_and(|src| !src.ends_with(".js"))
            {
                return Err("script entry must be JavaScript".into());
            }
            if scripts > 1 {
                return Err("only one script entry is supported".into());
            }
            let code = if let Some(src) = element.value().attr("src") {
                String::from_utf8(reference(files, entry, src)?.1.to_vec())
                    .map_err(|e| e.to_string())?
            } else {
                element.inner_html()
            };
            if IMPORT_SCAN_RE.is_match(&code) {
                return Err("use a single IIFE bundle without imports".into());
            }
        } else if tag == "link" {
            if element.value().attr("rel") != Some("stylesheet") {
                return Err("only stylesheet links are supported".into());
            }
            let (name, bytes) = reference(
                files,
                entry,
                element.value().attr("href").unwrap_or_default(),
            )?;
            css(
                files,
                &name,
                std::str::from_utf8(bytes).map_err(|e| e.to_string())?,
            )?;
        } else {
            if let Some(src) = element.value().attr("src") {
                reference(files, entry, src)?;
            }
            if element
                .value()
                .attr("href")
                .is_some_and(|v| !v.starts_with('#'))
            {
                return Err("only in-page links are supported".into());
            }
            if tag == "style" {
                css(files, entry, &element.inner_html())?;
            }
        }
    }
    Ok(())
}
