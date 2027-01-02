use crate::application::skin::{SkinDescriptor, SkinSource};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinVo {
    id: String,
    name: String,
    version: u32,
    source: SkinSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    variants: SkinVariantsVo,
    layout: BTreeMap<String, String>,
    resources: ResourceVo,
}

#[derive(Serialize)]
pub struct SkinVariantsVo {
    light: BTreeMap<String, String>,
    dark: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct ResourceVo {
    background: Option<String>,
    font: Option<String>,
    css: Option<String>,
}

impl From<SkinDescriptor> for SkinVo {
    fn from(descriptor: SkinDescriptor) -> Self {
        let skin = descriptor.skin;
        Self {
            id: skin.id,
            name: skin.name,
            version: skin.version,
            source: descriptor.source,
            provider_id: descriptor.provider_id,
            provider_name: descriptor.provider_name,
            revision: descriptor.revision,
            variants: SkinVariantsVo {
                light: skin.variants.light,
                dark: skin.variants.dark,
            },
            layout: skin.layout,
            resources: ResourceVo {
                background: skin.resources.background,
                font: skin.resources.font,
                css: skin.resources.css,
            },
        }
    }
}

#[derive(Serialize)]
pub struct ActiveSkinVo {
    pub skin: SkinVo,
}
#[derive(Serialize)]
pub struct ActivateSkinVo {
    pub skin: SkinVo,
}
#[derive(Serialize)]
pub struct InstallSkinVo {
    pub skin: SkinVo,
}
