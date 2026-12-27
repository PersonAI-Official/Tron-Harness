//! Build the importable reference capability pack with Framework's archive writer.
//!
//! `make capability-pages-example` runs this binary. Before writing the zip it:
//! 1. rebuilds `pomodoro-wasm` for `wasm32-wasip2` and copies the fresh
//!    artifact to `pages/wasm/pomodoro.wasm` (the zip never ships stale WASM);
//! 2. validates the pack directory through the Tron backend's shared
//!    [`validate_capability_pack_dir`]: manifest + declared resources/assets,
//!    `tron/surfaces.json`, `tron/agents.json` and `tron/navigation.json` — the
//!    same host-side rules the backend applies when importing an installed pack;
//! 3. writes `output/capability-pages-example.zip`.

use std::path::{Path, PathBuf};
use std::process::Command;

use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use tron_backend::application::agent::validate_capability_pack_dir;

type BoxError = Box<dyn std::error::Error>;

const PAGES_DIR: &str = "examples/capability-packs/pages";
const WASM_DIR: &str = "examples/capability-packs/pomodoro-wasm";
const WASM_TARGET: &str = "wasm32-wasip2";
const WASM_ARTIFACT: &str = "target/wasm32-wasip2/release/pomodoro_wasm.wasm";
const WASM_RESOURCE: &str = "wasm/pomodoro.wasm";

fn main() -> Result<(), BoxError> {
    let backend_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source = backend_dir.join(PAGES_DIR);
    let wasm_dir = backend_dir.join(WASM_DIR);

    rebuild_wasm(&wasm_dir, &source)?;

    // The example zip must ship the freshly rebuilt guest at the wasm module
    // the manifest points at; the shared validator then checks that the
    // module is declared, exists and is listed in `manifest.resources`.
    let manifest: CapabilityPackManifest = serde_json::from_slice(
        &std::fs::read(source.join("manifest.json"))
            .map_err(|error| format!("cannot read manifest.json: {error}"))?,
    )
    .map_err(|error| format!("invalid manifest.json: {error}"))?;
    if manifest
        .backend
        .as_ref()
        .and_then(|backend| backend.wasm_module())
        != Some(WASM_RESOURCE)
    {
        return Err(format!("manifest backend wasm module must be `{WASM_RESOURCE}`").into());
    }

    let validated = validate_capability_pack_dir(&source)
        .map_err(|error| format!("invalid capability pack directory: {error}"))?;
    println!(
        "validated `{}` {}: {} surface(s), {} agent(s), {} navigation menu(s)",
        validated.id,
        validated.version,
        validated.surfaces,
        validated.agents,
        validated.navigation_menus,
    );

    let archive = eliteforge_agent_capability_runtime::build_capability_archive(&source, None)?;
    let target = backend_dir.join("../output/capability-pages-example.zip");
    std::fs::create_dir_all(target.parent().ok_or("missing output directory")?)?;
    std::fs::write(&target, archive)?;
    println!("{}", target.display());
    Ok(())
}

/// Rebuild the sandboxed WASM guest and copy the fresh artifact into the page
/// root. The crate has its own `[workspace]` / `target/` so it never enters
/// Tron's build graph and is never stored inside the zip.
fn rebuild_wasm(wasm_dir: &Path, pages_dir: &Path) -> Result<(), BoxError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    println!("building pomodoro-wasm ({WASM_TARGET}, release)…");
    let status = Command::new(cargo)
        .arg("build")
        .arg("--manifest-path")
        .arg(wasm_dir.join("Cargo.toml"))
        .arg("--target")
        .arg(WASM_TARGET)
        .arg("--release")
        .status()?;
    if !status.success() {
        return Err(format!("pomodoro-wasm build failed with {status}").into());
    }
    let artifact = wasm_dir.join(WASM_ARTIFACT);
    let bytes = std::fs::read(&artifact)
        .map_err(|error| format!("missing wasm artifact {}: {error}", artifact.display()))?;
    if bytes.is_empty() {
        return Err("pomodoro-wasm build produced an empty artifact".into());
    }
    let destination = pages_dir.join(WASM_RESOURCE);
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&destination, &bytes)?;
    println!("updated {} ({} bytes)", destination.display(), bytes.len());
    Ok(())
}
