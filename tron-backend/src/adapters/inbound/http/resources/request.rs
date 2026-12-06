use serde::Deserialize;

use crate::{
    application::resource::{
        ResourceBinaryDownloadCommand, ResourceBinaryUploadCommand, ResourceCreateCommand,
        ResourceDeleteCommand, ResourceGetQuery, ResourcePageQuery, ResourceUpdateCommand,
    },
    domain::resource::{
        ResourceError, ResourceKind, ResourceProducerKind, ResourceSourceKind,
        normalize_resource_category, validate_resource_code,
    },
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourcePageRequest {
    pub workspace_code: String,
    pub kinds: Vec<ResourceKind>,
    pub source_kind: Option<ResourceSourceKind>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub producer_kind: Option<ResourceProducerKind>,
    pub search: Option<String>,
    pub current: usize,
    pub size: usize,
}

impl From<ResourcePageRequest> for ResourcePageQuery {
    fn from(value: ResourcePageRequest) -> Self {
        Self {
            workspace_code: value.workspace_code,
            kinds: value.kinds,
            source_kind: value.source_kind,
            category: value.category,
            producer_kind: value.producer_kind,
            search: value.search,
            current: value.current,
            size: value.size,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceGetRequest {
    pub workspace_code: String,
    pub resource_code: String,
}

impl From<ResourceGetRequest> for ResourceGetQuery {
    fn from(value: ResourceGetRequest) -> Self {
        Self {
            workspace_code: value.workspace_code,
            resource_code: value.resource_code,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceCreateRequest {
    pub workspace_code: String,
    pub resource_code: String,
    pub kind: ResourceKind,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    pub allow_inheritance: bool,
    #[serde(default)]
    pub project_code: Option<String>,
    #[serde(default)]
    pub directory_code: Option<String>,
}

impl TryFrom<ResourceCreateRequest> for ResourceCreateCommand {
    type Error = ResourceError;

    fn try_from(value: ResourceCreateRequest) -> Result<Self, Self::Error> {
        validate_non_blank(&value.workspace_code, "workspaceCode")?;
        validate_code(&value.resource_code, "resourceCode")?;
        validate_non_blank(&value.name, "name")?;
        if !value.kind.is_file_kind() {
            return Err(ResourceError::InvalidField {
                field: "kind".to_string(),
                reason: localized_reason("resource.error.reason.file_kind"),
            });
        }
        let category = validate_category(value.category.as_deref().unwrap_or_default())?;
        Ok(Self {
            workspace_code: value.workspace_code,
            resource_code: value.resource_code,
            kind: value.kind,
            name: value.name,
            description: value.description.unwrap_or_default(),
            category,
            allow_inheritance: value.allow_inheritance,
            producer_kind: Some(ResourceProducerKind::Manual),
            producer_agent_code: None,
            producer_project_code: value.project_code,
            producer_directory_code: value.directory_code,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceUpdateRequest {
    pub workspace_code: String,
    pub resource_code: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub allow_inheritance: Option<bool>,
}

impl TryFrom<ResourceUpdateRequest> for ResourceUpdateCommand {
    type Error = ResourceError;

    fn try_from(value: ResourceUpdateRequest) -> Result<Self, Self::Error> {
        validate_non_blank(&value.workspace_code, "workspaceCode")?;
        validate_code(&value.resource_code, "resourceCode")?;
        if value
            .name
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(ResourceError::InvalidField {
                field: "name".to_string(),
                reason: localized_reason("resource.error.reason.not_blank"),
            });
        }
        let category = value
            .category
            .as_deref()
            .map(validate_category)
            .transpose()?;
        Ok(Self {
            workspace_code: value.workspace_code,
            resource_code: value.resource_code,
            name: value.name,
            description: value.description,
            category,
            allow_inheritance: value.allow_inheritance,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceDeleteRequest {
    pub workspace_code: String,
    pub resource_code: String,
}

impl From<ResourceDeleteRequest> for ResourceDeleteCommand {
    fn from(value: ResourceDeleteRequest) -> Self {
        Self {
            workspace_code: value.workspace_code,
            resource_code: value.resource_code,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceBinaryDownloadRequest {
    pub workspace_code: String,
    pub resource_code: String,
}

impl From<ResourceBinaryDownloadRequest> for ResourceBinaryDownloadCommand {
    fn from(value: ResourceBinaryDownloadRequest) -> Self {
        Self {
            workspace_code: value.workspace_code,
            resource_code: value.resource_code,
        }
    }
}

/// Translate a structured validation reason with the request locale carried by
/// the authenticated request scope.
/// Locale-independent validation reason; the display layer renders it with the
/// request locale.
fn localized_reason(key: &'static str) -> String {
    crate::shared::i18n_message::MessageText::new(key).encode()
}

fn validate_non_blank(value: &str, field: &str) -> Result<(), ResourceError> {
    if value.trim().is_empty() {
        return Err(ResourceError::InvalidField {
            field: field.to_string(),
            reason: localized_reason("resource.error.reason.not_blank"),
        });
    }
    Ok(())
}

fn validate_code(value: &str, field: &str) -> Result<(), ResourceError> {
    validate_resource_code(value).map_err(|error| match error {
        ResourceError::InvalidCode => ResourceError::InvalidField {
            field: field.to_string(),
            reason: localized_reason("resource.error.reason.invalid_code"),
        },
        error => error,
    })
}

fn validate_category(value: &str) -> Result<String, ResourceError> {
    normalize_resource_category(value).map_err(|_| ResourceError::InvalidField {
        field: "category".to_string(),
        reason: localized_reason("resource.error.reason.invalid_category"),
    })
}

pub fn binary_upload_command(
    workspace_code: &str,
    resource_code: &str,
) -> Result<ResourceBinaryUploadCommand, ResourceError> {
    if workspace_code.trim().is_empty() {
        return Err(ResourceError::WorkspaceRequired);
    }
    validate_code(resource_code, "resourceCode")?;
    Ok(ResourceBinaryUploadCommand {
        workspace_code: workspace_code.to_string(),
        resource_code: resource_code.to_string(),
    })
}
