use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct CapabilityState {
    packs: BTreeMap<String, bool>,
    extensions: BTreeMap<String, bool>,
    #[serde(default)]
    uninstalled_builtins: BTreeSet<String>,
    #[serde(default)]
    configurations: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    failures: BTreeMap<String, super::host_pack_isolation::PackFailure>,
}

fn read_state(path: &Path) -> Result<CapabilityState, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn load_pack_configuration(
    path: &Path,
    id: &str,
) -> Result<Option<serde_json::Value>, String> {
    Ok(read_state(path)?.configurations.remove(id))
}

pub(super) fn persist_pack_configuration(
    path: &Path,
    id: &str,
    configuration: Option<serde_json::Value>,
) -> Result<(), String> {
    let mut state = read_state(path)?;
    if let Some(configuration) = configuration {
        state.configurations.insert(id.to_owned(), configuration);
    } else {
        state.configurations.remove(id);
    }
    write_state(path, &state)
}

pub(super) fn load_capability_state(
    path: &Path,
) -> (
    BTreeMap<String, bool>,
    BTreeMap<String, bool>,
    BTreeSet<String>,
) {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<CapabilityState>(&bytes).ok())
        .map(|state| (state.packs, state.extensions, state.uninstalled_builtins))
        .unwrap_or_default()
}

pub(super) fn persist_capability_state(
    path: &Path,
    packs: &BTreeMap<String, bool>,
    extensions: &BTreeMap<String, bool>,
) -> Result<(), String> {
    let previous = read_state(path)?;
    let state = CapabilityState {
        packs: packs.clone(),
        extensions: extensions.clone(),
        uninstalled_builtins: previous.uninstalled_builtins,
        configurations: previous.configurations,
        failures: previous.failures,
    };
    write_state(path, &state)
}

pub(super) fn persist_capability_state_with_uninstalled(
    path: &Path,
    packs: &BTreeMap<String, bool>,
    extensions: &BTreeMap<String, bool>,
    uninstalled_builtins: &BTreeSet<String>,
) -> Result<(), String> {
    let previous = read_state(path)?;
    let state = CapabilityState {
        packs: packs.clone(),
        extensions: extensions.clone(),
        uninstalled_builtins: uninstalled_builtins.clone(),
        configurations: previous.configurations,
        failures: previous.failures,
    };
    write_state(path, &state)
}

pub(super) fn load_pack_failures(
    path: &Path,
) -> BTreeMap<String, super::host_pack_isolation::PackFailure> {
    read_state(path)
        .map(|state| state.failures)
        .unwrap_or_default()
}

pub(super) fn persist_pack_failures(
    path: &Path,
    failures: BTreeMap<String, super::host_pack_isolation::PackFailure>,
) -> Result<(), String> {
    let mut state = read_state(path)?;
    state.failures = failures;
    write_state(path, &state)
}

fn write_state(path: &Path, state: &CapabilityState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(state).map_err(|error| error.to_string())?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    fs::rename(temp, path).map_err(|error| error.to_string())
}
