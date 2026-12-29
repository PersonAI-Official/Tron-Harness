//! Extensible agent avatar registry (Open-Closed Principle).
//!
//! New avatar sources (capability packs, user uploads, themes, etc.) implement
//! [`AgentAvatarProvider`] and register via
//! [`AgentManagementService::register_avatar_provider`]. Validation and listing
//! never hardcode source-specific branches.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use super::*;

pub const DEFAULT_AVATAR_ID: &str = "robot";
pub const BUILTIN_AVATAR_SOURCE: &str = "builtin";

/// Built-in bundled avatar identifiers (single backend source of truth).
pub const BUILTIN_AVATAR_IDS: &[&str] = &[
    "robot",
    "fox",
    "cat",
    "owl",
    "astronaut",
    "wizard",
    "panda",
    "frog",
    "penguin",
    "raccoon",
    "rabbit",
    "dragon",
    "neo",
    "kucha",
    "sun",
    "moon",
    "earth",
    "mars",
    "mercury",
    "jupiter",
    "pig",
    "dog",
    "cow",
    "sheep",
    "horse",
    "snake",
    "rat",
    "chinese-dragon",
    "black-hole",
    "red-blue-pills",
    "tibo",
    "codex",
    "deepseek",
    "opencode",
    "antigravity",
];

/// One selectable agent avatar exposed by an [`AgentAvatarProvider`].
#[derive(Clone, Debug)]
pub struct AgentAvatarDescriptor {
    /// Stable persisted identifier stored in `avatar_id`.
    pub id: String,
    /// Source kind identifier (for example `"builtin"` or `"pack"`).
    pub source: String,
    /// Optional provider grouping id (for example capability pack id).
    pub provider_id: Option<String>,
    /// Optional provider display name for grouping in the picker.
    pub provider_name: Option<String>,
    /// Localized display label keyed by locale tag (`zh-CN`, `en-US`, ...).
    /// May be empty for built-in avatars whose labels live in frontend i18n.
    pub label: BTreeMap<String, String>,
    /// Optional server URL for serving the avatar image.
    /// Absent for avatars bundled directly in the frontend.
    pub image_url: Option<String>,
    /// Whether the renderer should apply pixelated image scaling.
    pub pixelated: bool,
}

/// Extension point for supplying selectable agent avatars.
pub trait AgentAvatarProvider: Send + Sync {
    /// Return all currently available avatars from this provider.
    fn list(&self) -> Vec<AgentAvatarDescriptor>;

    /// Return `true` when `avatar_id` is currently valid in this provider.
    /// Providers with large catalogs may override this for O(1) lookup.
    fn contains(&self, avatar_id: &str) -> bool {
        self.list().iter().any(|avatar| avatar.id == avatar_id)
    }
}

/// Default provider backed by the bundled built-in avatar list.
struct BuiltinAvatarProvider;

impl AgentAvatarProvider for BuiltinAvatarProvider {
    fn list(&self) -> Vec<AgentAvatarDescriptor> {
        BUILTIN_AVATAR_IDS
            .iter()
            .map(|id| AgentAvatarDescriptor {
                id: (*id).to_owned(),
                source: BUILTIN_AVATAR_SOURCE.to_owned(),
                provider_id: None,
                provider_name: None,
                label: BTreeMap::new(),
                image_url: None,
                pixelated: true,
            })
            .collect()
    }

    fn contains(&self, avatar_id: &str) -> bool {
        BUILTIN_AVATAR_IDS.contains(&avatar_id)
    }
}

/// Thread-safe registry composing ordered [`AgentAvatarProvider`] instances.
#[derive(Clone)]
pub struct AgentAvatarRegistry {
    providers: Arc<RwLock<Vec<Arc<dyn AgentAvatarProvider>>>>,
}

impl AgentAvatarRegistry {
    pub fn with_builtins() -> Self {
        Self {
            providers: Arc::new(RwLock::new(vec![Arc::new(BuiltinAvatarProvider)])),
        }
    }

    pub fn register(&self, provider: Arc<dyn AgentAvatarProvider>) {
        self.providers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(provider);
    }

    pub fn list(&self) -> Vec<AgentAvatarDescriptor> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        for provider in providers {
            for descriptor in provider.list() {
                if seen.insert(descriptor.id.clone()) {
                    result.push(descriptor);
                }
            }
        }
        result
    }

    pub fn contains(&self, avatar_id: &str) -> bool {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        providers
            .iter()
            .any(|provider| provider.contains(avatar_id))
    }
}

impl Default for AgentAvatarRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl AgentManagementService {
    /// Register an additional avatar provider (for example capability packs).
    pub fn register_avatar_provider(&self, provider: Arc<dyn AgentAvatarProvider>) {
        self.avatars.register(provider);
    }

    /// List all currently selectable avatars across every registered provider.
    pub fn list_avatars(&self) -> Vec<AgentAvatarDescriptor> {
        self.avatars.list()
    }

    /// Validate an avatar identifier against all registered avatar providers.
    pub(super) fn validate_avatar_id(
        &self,
        id: Option<&str>,
    ) -> Result<String, AgentManagementError> {
        let id = id.unwrap_or(DEFAULT_AVATAR_ID);
        if self.avatars.contains(id) {
            Ok(id.to_owned())
        } else {
            Err(AgentManagementError::InternalAgentDefinitionInvalid)
        }
    }
}
