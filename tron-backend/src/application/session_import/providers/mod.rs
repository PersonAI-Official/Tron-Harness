pub mod codex;
pub mod dsh;
pub mod grouping;
pub mod opencode;
pub mod types;

#[cfg(test)]
mod tests;

pub use grouping::{
    MergedWorkspaceGroup, group_discovered_sessions, normalize_path, should_use_default_bucket,
};
pub use types::*;

use std::collections::HashSet;
use std::path::PathBuf;

pub fn resolve_default_root(provider: ImportSourceKind) -> Option<PathBuf> {
    match provider {
        ImportSourceKind::OpenCode => opencode::default_root(),
        ImportSourceKind::Codex => codex::default_root(),
        ImportSourceKind::Dsh => dsh::default_root(),
    }
}

pub fn quick_probe(tron_managed: &HashSet<(ImportSourceKind, String)>) -> Vec<SourceProbeSummary> {
    std::thread::scope(|scope| {
        let probes = ImportSourceKind::ALL.map(|provider| {
            scope.spawn(move || match provider {
                ImportSourceKind::OpenCode => opencode::quick_probe(tron_managed),
                ImportSourceKind::Codex => codex::quick_probe(tron_managed),
                ImportSourceKind::Dsh => dsh::quick_probe(tron_managed),
            })
        });
        probes
            .into_iter()
            .zip(ImportSourceKind::ALL)
            .map(|(probe, provider)| {
                probe.join().unwrap_or_else(|_| {
                    SourceProbeSummary::with_error(
                        provider,
                        resolve_default_root(provider),
                        "session source probe stopped",
                    )
                })
            })
            .collect()
    })
}

pub fn discover_provider(
    provider: ImportSourceKind,
    tron_managed: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    match provider {
        ImportSourceKind::OpenCode => opencode::discover(tron_managed),
        ImportSourceKind::Codex => codex::discover(tron_managed),
        ImportSourceKind::Dsh => dsh::discover(tron_managed),
    }
}

pub fn discover_all(
    providers: &[ImportSourceKind],
    tron_managed: &HashSet<(ImportSourceKind, String)>,
) -> (Vec<SourceProbeSummary>, Vec<MergedWorkspaceGroup>) {
    let target_providers: Vec<ImportSourceKind> = if providers.is_empty() {
        ImportSourceKind::ALL.to_vec()
    } else {
        providers.to_vec()
    };

    let mut summaries = Vec::with_capacity(target_providers.len());
    let mut all_workspaces = Vec::new();
    let mut all_sessions = Vec::new();

    for provider in target_providers {
        let result = discover_provider(provider, tron_managed);
        summaries.push(result.summary);
        all_workspaces.extend(result.workspaces);
        all_sessions.extend(result.sessions);
    }

    let groups = group_discovered_sessions(&all_workspaces, all_sessions);
    (summaries, groups)
}

pub fn load_transcript(
    provider: ImportSourceKind,
    external_session_id: &str,
    tron_managed: &HashSet<(ImportSourceKind, String)>,
) -> Result<ImportedTranscript, String> {
    match provider {
        ImportSourceKind::OpenCode => opencode::load_transcript(external_session_id, tron_managed),
        ImportSourceKind::Codex => codex::load_transcript(external_session_id, tron_managed),
        ImportSourceKind::Dsh => dsh::load_transcript(external_session_id, tron_managed),
    }
}
