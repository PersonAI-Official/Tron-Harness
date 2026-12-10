use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillSourceType {
    Marketplace,
    GitHub,
    Git,
    Url,
    Local,
    Manual,
    BuiltIn,
    MemAssist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillUpdateStatus {
    Unknown,
    UpToDate,
    UpdateAvailable,
    Manual,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillManagedBy {
    Cli,
    Manual,
    BuiltIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSearchMode {
    Find,
    Repo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrySkill {
    pub skill_name: String,
    pub provider_pack_id: Option<String>,
    pub available: bool,
    pub source_ref: String,
    pub source_type: SkillSourceType,
    pub registry_path: String,
    pub declared_version: Option<String>,
    pub update_status: SkillUpdateStatus,
    pub managed_by: SkillManagedBy,
    pub last_checked_at: Option<String>,
    pub last_updated_at: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSkillAssignment {
    pub agent_code: String,
    pub skill_name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySkillListItem {
    pub skill_name: String,
    pub provider_pack_id: Option<String>,
    pub available: bool,
    pub source_ref: String,
    pub description: Option<String>,
    pub source_type: SkillSourceType,
    pub registry_path: String,
    pub declared_version: Option<String>,
    pub update_status: SkillUpdateStatus,
    pub managed_by: SkillManagedBy,
    pub last_checked_at: Option<String>,
    pub last_updated_at: Option<String>,
    pub last_error: Option<String>,
    pub assigned_agent_count: usize,
    pub assigned: bool,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySkillFile {
    pub path: String,
    pub is_markdown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySkillDetail {
    pub skill_name: String,
    pub provider_pack_id: Option<String>,
    pub available: bool,
    pub source_ref: String,
    pub source_type: SkillSourceType,
    pub registry_path: String,
    pub declared_version: Option<String>,
    pub update_status: SkillUpdateStatus,
    pub managed_by: SkillManagedBy,
    pub last_checked_at: Option<String>,
    pub last_updated_at: Option<String>,
    pub last_error: Option<String>,
    pub skill_markdown: String,
    pub files: Vec<RegistrySkillFile>,
    pub assigned_agent_count: usize,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSearchCandidate {
    pub package_ref: String,
    pub source_ref: String,
    pub skill_name: String,
    pub description: Option<String>,
    pub installs_label: Option<String>,
    pub detail_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRegistryMutationResult {
    pub skill_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRegistryUninstallResult {
    pub skill_name: String,
    pub removed_assignments_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRegistrySyncResult {
    pub registry_root: String,
    pub discovered_count: usize,
    pub removed_count: usize,
    pub checked: bool,
    pub updated: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySkillListQuery {
    pub search: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillError {
    SearchQueryRequired,
    SourceRefRequired,
    SkillNameRequired,
    InvalidAgent,
    Unavailable,
    NotFound,
    DuplicateSkill,
    InvalidRegistryPath,
    StorageFailure,
    CommandFailed,
}

impl fmt::Display for SkillError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SearchQueryRequired => formatter.write_str("search query is required"),
            Self::SourceRefRequired => formatter.write_str("sourceRef is required"),
            Self::SkillNameRequired => formatter.write_str("skillName is required"),
            Self::InvalidAgent => formatter.write_str("internal agent was not found"),
            Self::Unavailable => formatter.write_str("skill is unavailable"),
            Self::NotFound => formatter.write_str("skill was not found"),
            Self::DuplicateSkill => {
                formatter.write_str("skill name conflicts with an installed skill")
            }
            Self::InvalidRegistryPath => formatter.write_str("invalid skill registry path"),
            Self::StorageFailure => formatter.write_str("skill storage failure"),
            Self::CommandFailed => formatter.write_str("skills command failed"),
        }
    }
}

impl Error for SkillError {}
