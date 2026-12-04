use serde::{Deserialize, Serialize};

use crate::domain::session_import::{
    DuplicatePolicy, ImportItemStatus, ImportJobStatus, ImportSourceKind, OnboardingAction,
    OnboardingStatus, WorkspaceMappingMode,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDetectedSourceDto {
    pub provider: ImportSourceKind,
    pub available: bool,
    pub root_path: Option<String>,
    pub workspace_count: usize,
    pub session_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingStatusResponse {
    pub should_prompt: bool,
    pub status: OnboardingStatus,
    pub detected_sources: Vec<OnboardingDetectedSourceDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDismissRequest {
    pub action: OnboardingAction,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDismissResponse {
    pub status: OnboardingStatus,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSessionsRequest {
    pub workspace_code: Option<String>,
    #[serde(default)]
    pub providers: Option<Vec<ImportSourceKind>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSourceSummaryDto {
    pub provider: ImportSourceKind,
    pub available: bool,
    pub root_path: Option<String>,
    pub workspace_count: usize,
    pub session_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSessionItemDto {
    pub external_session_id: String,
    pub provider: ImportSourceKind,
    pub title: String,
    pub turn_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
    pub cwd: Option<String>,
    pub already_imported: bool,
    pub existing_tron_session_code: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverWorkspaceGroupDto {
    pub group_key: String,
    pub display_name: String,
    pub canonical_path: Option<String>,
    pub is_default_bucket: bool,
    pub providers: Vec<ImportSourceKind>,
    pub suggested_mode: WorkspaceMappingMode,
    pub matched_directory_code: Option<String>,
    pub can_register: bool,
    pub sessions: Vec<DiscoverSessionItemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSessionsResponse {
    pub workspace_code: String,
    pub sources: Vec<DiscoverSourceSummaryDto>,
    pub workspace_groups: Vec<DiscoverWorkspaceGroupDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceMappingInput {
    pub group_key: String,
    pub mode: WorkspaceMappingMode,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub target_directory_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSelectionInput {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub group_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartImportJobRequest {
    pub workspace_code: String,
    #[serde(default)]
    pub workspace_mappings: Vec<WorkspaceMappingInput>,
    #[serde(default)]
    pub selections: Vec<SessionSelectionInput>,
    #[serde(default)]
    pub duplicate_policy: DuplicatePolicy,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartImportJobResponse {
    pub job_id: String,
    pub total: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWorkspaceDto {
    pub group_key: String,
    pub directory_code: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportJobItemDto {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub title: String,
    pub status: ImportItemStatus,
    pub tron_session_code: Option<String>,
    pub tron_workspace_code: Option<String>,
    pub bound_agent_code: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetImportJobResponse {
    pub job_id: String,
    pub status: ImportJobStatus,
    pub processed: usize,
    pub total: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_title: Option<String>,
    pub reused_workspace_count: usize,
    pub created_workspaces: Vec<CreatedWorkspaceDto>,
    pub items: Vec<ImportJobItemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelImportJobResponse {
    pub cancelled: bool,
}
