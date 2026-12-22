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

/// Usage README for a built-in capability pack, localized for the interface.
pub(super) fn builtin_readme(id: &str, locale: &str) -> Option<String> {
    let key = match id {
        "framework.external-agent" => "agent_runtime.capability.pack.external_agent.readme",
        "framework.local-first" => "agent_runtime.capability.pack.local_first.readme",
        eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK => {
            "agent_runtime.capability.pack.agent_collaboration.readme"
        }
        eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID => {
            "agent_runtime.capability.pack.a2ui.readme"
        }
        "framework.personai" => "agent_runtime.capability.pack.personai.readme",
        eliteforge_agent_capability_official_development::PACK_ID => {
            "agent_runtime.capability.pack.development.readme"
        }
        eliteforge_agent_capability_official_remote_access::PACK_ID => {
            "agent_runtime.capability.pack.remote_access.readme"
        }
        "auto-routing" => "agent_runtime.capability.pack.auto_routing.readme",
        "tron.harness" => "agent_runtime.capability.pack.tron_harness.readme",
        _ => return None,
    };
    Some(tron_i18n::translate(locale, key).into_owned())
}
