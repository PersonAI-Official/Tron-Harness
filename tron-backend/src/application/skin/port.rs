use std::sync::Arc;

use serde::Serialize;

use super::SkinError;
use crate::domain::skin::Skin;

pub const PACK_SKIN_PREFIX: &str = "pack:";
const BUILTIN_SKIN_IDS: [&str; 3] = ["default", "brand", "matrix"];

pub fn is_pack_skin_id(id: &str) -> bool {
    id.starts_with(PACK_SKIN_PREFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinSource {
    Builtin,
    Imported,
    Pack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinDescriptor {
    pub skin: Skin,
    pub source: SkinSource,
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub revision: Option<String>,
}

impl SkinDescriptor {
    pub fn from_local(skin: Skin) -> Self {
        let source = if BUILTIN_SKIN_IDS.contains(&skin.id.as_str()) {
            SkinSource::Builtin
        } else {
            SkinSource::Imported
        };
        Self {
            skin,
            source,
            provider_id: None,
            provider_name: None,
            revision: None,
        }
    }
}

pub trait SkinStore: Send + Sync {
    fn list(&self) -> Result<Vec<Skin>, SkinError>;
    fn get(&self, id: &str) -> Result<Skin, SkinError>;
    fn active(&self) -> Result<Skin, SkinError>;
    fn active_id(&self) -> Result<Option<String>, SkinError>;
    fn set_active_id(&self, id: &str) -> Result<(), SkinError>;
    fn activate(&self, id: &str) -> Result<Skin, SkinError>;
    fn install(&self, bytes: &[u8]) -> Result<Skin, SkinError>;
    fn uninstall(&self, id: &str) -> Result<(), SkinError>;
    fn resource(&self, id: &str, path: &str) -> Result<Vec<u8>, SkinError>;
}

/// Read-only provider for themes contributed by active capability packs.
pub trait PackSkinProvider: Send + Sync {
    fn list(&self) -> Vec<SkinDescriptor>;
    fn get(&self, id: &str) -> Option<SkinDescriptor>;
    fn resource(&self, id: &str, path: &str) -> Result<Vec<u8>, SkinError>;
    fn bind_on_change(&self, callback: Arc<dyn Fn() + Send + Sync>);
}
