use std::collections::BTreeSet;

use crate::{
    application::resource::{
        ResourceCommitBinary, ResourceCommitResult, ResourceCreateCommand, ResourceDeleteCommand,
        ResourceDeleteResult, ResourceFileSummary, ResourceGetQuery, ResourcePage,
        ResourcePageQuery, ResourceRecord, ResourceUpdateCommand,
    },
    domain::resource::{
        ManagedResource, ResourceError, ResourceProducerKind, ResourceProvenance,
        ResourceSourceKind, normalize_resource_category, validate_resource_code,
    },
    shared::{
        event_bus::{BusActorRef, BusEventDraft},
        time::current_timestamp,
    },
};

use super::{ResourceService, binaries::StoreFileResource};

impl ResourceService {
    pub fn query_resources(
        &self,
        actor_user_code: &str,
        query: ResourcePageQuery,
    ) -> Result<ResourcePage, ResourceError> {
        self.query_resource_records(actor_user_code, query)
    }

    fn query_resource_records(
        &self,
        actor_user_code: &str,
        query: ResourcePageQuery,
    ) -> Result<ResourcePage, ResourceError> {
        let workspace_code = self.workspace_scope(actor_user_code, &query.workspace_code, false)?;
        let scoped_records = self
            .effective_resources(&workspace_code)?
            .into_values()
            .filter(|effective| {
                self.resource_read_allowed(
                    actor_user_code,
                    effective.resource.workspace_code(),
                    effective.resource.resource_code(),
                )
            })
            .map(|effective| {
                self.resource_record(&effective.resource, effective.source_kind, false)
            })
            .collect::<Vec<_>>();
        let categories = scoped_records
            .iter()
            .filter(|record| query.kinds.is_empty() || query.kinds.contains(&record.kind))
            .map(|record| record.category.trim())
            .filter(|category| !category.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let category_filter = query
            .category
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        let search_filter = query
            .search
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        let mut records = scoped_records
            .into_iter()
            .filter(|record| query.kinds.is_empty() || query.kinds.contains(&record.kind))
            .filter(|record| {
                query
                    .source_kind
                    .is_none_or(|source_kind| source_kind == record.source_kind)
            })
            .filter(|record| {
                query.producer_kind.is_none_or(|producer_kind| {
                    record.provenance.producer_kind == Some(producer_kind)
                })
            })
            .filter(|record| {
                category_filter
                    .as_deref()
                    .is_none_or(|target| record.category.trim().to_lowercase() == target)
            })
            .filter(|record| {
                search_filter.as_deref().is_none_or(|search| {
                    record.resource_code.to_lowercase().contains(search)
                        || record.name.to_lowercase().contains(search)
                        || record.description.to_lowercase().contains(search)
                        || record.category.to_lowercase().contains(search)
                        || record
                            .provenance
                            .project_name
                            .as_deref()
                            .is_some_and(|value| value.to_lowercase().contains(search))
                        || record
                            .provenance
                            .directory_name
                            .as_deref()
                            .is_some_and(|value| value.to_lowercase().contains(search))
                        || record
                            .provenance
                            .agent_name
                            .as_deref()
                            .is_some_and(|value| value.to_lowercase().contains(search))
                        || record
                            .provenance
                            .agent_code
                            .as_deref()
                            .is_some_and(|value| value.to_lowercase().contains(search))
                })
            })
            .collect::<Vec<_>>();
        records.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.resource_code.cmp(&right.resource_code))
        });
        let total = records.len();
        let (current, size, start, end) = page_bounds(query.current, query.size, total);
        Ok(ResourcePage {
            current,
            size,
            total,
            records: records[start..end].to_vec(),
            categories,
        })
    }

    pub fn get_resource(
        &self,
        actor_user_code: &str,
        query: ResourceGetQuery,
    ) -> Result<ResourceRecord, ResourceError> {
        validate_resource_code(&query.resource_code)?;
        let workspace_code = self.workspace_scope(actor_user_code, &query.workspace_code, false)?;
        let resource = self
            .effective_resources(&workspace_code)?
            .remove(&query.resource_code)
            .ok_or(ResourceError::NotFound)?;
        self.authorize_resource_read(
            actor_user_code,
            resource.resource.workspace_code(),
            resource.resource.resource_code(),
        )?;
        Ok(self.resource_record(&resource.resource, resource.source_kind, true))
    }

    pub fn create_file_resource(
        &self,
        actor_user_code: &str,
        command: ResourceCreateCommand,
        binary: Option<ResourceCommitBinary>,
    ) -> Result<ResourceCommitResult, ResourceError> {
        validate_resource_code(&command.resource_code)?;
        if !command.kind.is_file_kind() {
            return Err(ResourceError::InvalidInput);
        }
        let mut binary = binary.ok_or(ResourceError::InvalidInput)?;
        if command.name.trim().is_empty() {
            return Err(ResourceError::InvalidInput);
        }
        let category = normalize_resource_category(&command.category)?;
        let workspace_code =
            self.workspace_scope(actor_user_code, &command.workspace_code, true)?;
        self.authorize_resource_read(actor_user_code, &workspace_code, &command.resource_code)?;
        self.ensure_resource_create_is_available(&workspace_code, &command.resource_code)?;
        let provenance = ResourceProvenance {
            producer_kind: Some(
                command
                    .producer_kind
                    .unwrap_or(ResourceProducerKind::Manual),
            ),
            user_code: trim_optional(Some(actor_user_code)),
            agent_code: trim_optional(command.producer_agent_code.as_deref()),
            agent_name: None,
            project_code: trim_optional(command.producer_project_code.as_deref()),
            project_name: None,
            directory_code: trim_optional(command.producer_directory_code.as_deref()),
            directory_name: None,
        };
        let record = self.store_file_resource(
            StoreFileResource {
                workspace_code: &workspace_code,
                resource_code: &command.resource_code,
                kind: command.kind,
                name: &command.name,
                description: &command.description,
                category: &category,
                provenance,
                allow_inheritance: command.allow_inheritance,
                file_name: &binary.file_name,
            },
            &mut binary.source,
        )?;
        self.publish_resource_audit(
            actor_user_code,
            &ManagedResource::File(record.clone()),
            "resource.created",
        );
        Ok(ResourceCommitResult {
            resource_code: record.resource_code,
            kind: record.kind,
        })
    }

    pub fn update_resource(
        &self,
        actor_user_code: &str,
        command: ResourceUpdateCommand,
    ) -> Result<ResourceCommitResult, ResourceError> {
        validate_resource_code(&command.resource_code)?;
        let workspace_code =
            self.workspace_scope(actor_user_code, &command.workspace_code, true)?;
        self.authorize_resource_mutation(actor_user_code, &workspace_code, &command.resource_code)?;
        let kind = match self.managed_resource(&workspace_code, &command.resource_code)? {
            Some(ManagedResource::File(mut record)) => {
                apply_name(&mut record.name, command.name.as_deref())?;
                apply_description(&mut record.description, command.description.as_deref());
                apply_category(&mut record.category, command.category.as_deref())?;
                apply_inheritance(&mut record.allow_inheritance, command.allow_inheritance);
                record.updated_at = current_timestamp();
                if !self.repository(|repository| repository.update_file(&record))? {
                    return Err(ResourceError::Conflict);
                }
                self.publish_resource_audit(
                    actor_user_code,
                    &ManagedResource::File(record.clone()),
                    "resource.updated",
                );
                record.kind
            }
            None => return Err(ResourceError::NotFound),
        };
        Ok(ResourceCommitResult {
            resource_code: command.resource_code,
            kind,
        })
    }

    pub fn delete_resource(
        &self,
        actor_user_code: &str,
        command: ResourceDeleteCommand,
    ) -> Result<ResourceDeleteResult, ResourceError> {
        self.delete_owned_resource(actor_user_code, command)
    }

    fn delete_owned_resource(
        &self,
        actor_user_code: &str,
        command: ResourceDeleteCommand,
    ) -> Result<ResourceDeleteResult, ResourceError> {
        validate_resource_code(&command.resource_code)?;
        let workspace_code =
            self.workspace_scope(actor_user_code, &command.workspace_code, true)?;
        let resource = self
            .managed_resource(&workspace_code, &command.resource_code)?
            .ok_or(ResourceError::NotFound)?;
        self.authorize_resource_mutation(actor_user_code, &workspace_code, &command.resource_code)?;
        let deleted = match resource {
            ManagedResource::File(record) => {
                let deleted = self.repository(|repository| {
                    repository.delete_file(&workspace_code, &command.resource_code, record.revision)
                })?;
                if !deleted {
                    return Err(ResourceError::Conflict);
                }
                self.delete_unreferenced_locator(&record.storage_locator);
                true
            }
        };
        self.publish_resource_audit_code(
            actor_user_code,
            &workspace_code,
            &command.resource_code,
            "resource.deleted",
        );
        Ok(ResourceDeleteResult {
            resource_code: command.resource_code,
            deleted,
        })
    }

    pub(super) fn resource_record(
        &self,
        resource: &ManagedResource,
        source_kind: ResourceSourceKind,
        _include_attributes: bool,
    ) -> ResourceRecord {
        match resource {
            ManagedResource::File(record) => ResourceRecord {
                workspace_code: record.workspace_code.clone(),
                source_kind,
                resource_code: record.resource_code.clone(),
                kind: record.kind,
                name: record.name.clone(),
                description: record.description.clone(),
                category: record.category.clone(),
                provenance: record.provenance.clone(),
                allow_inheritance: record.allow_inheritance,
                file: Some(ResourceFileSummary {
                    file_name: record.file_name.clone(),
                    file_extension: record.file_extension.clone(),
                    byte_size: record.byte_size,
                }),
                attributes: None,
                created_at: record.created_at.clone(),
                updated_at: record.updated_at.clone(),
            },
        }
    }

    pub(super) fn publish_resource_audit(
        &self,
        actor_user_code: &str,
        resource: &ManagedResource,
        event: &'static str,
    ) {
        self.publish_resource_audit_code(
            actor_user_code,
            resource.workspace_code(),
            resource.resource_code(),
            event,
        );
    }

    fn publish_resource_audit_code(
        &self,
        actor_user_code: &str,
        workspace_code: &str,
        resource_code: &str,
        event: &'static str,
    ) {
        let _ = self.event_bus.publish(
            BusEventDraft::audit(event, "resource_service")
                .subject("resource", resource_code.to_string())
                .actor(BusActorRef {
                    user_code: actor_user_code.to_string(),
                    username: actor_user_code.to_string(),
                })
                .summary("Resource changed")
                .attr("workspaceCode", workspace_code.to_string()),
        );
    }
}

fn apply_name(target: &mut String, value: Option<&str>) -> Result<(), ResourceError> {
    if let Some(value) = value {
        let value = value.trim();
        if value.is_empty() {
            return Err(ResourceError::InvalidInput);
        }
        *target = value.to_string();
    }
    Ok(())
}

fn apply_description(target: &mut String, value: Option<&str>) {
    if let Some(value) = value {
        *target = value.trim().to_string();
    }
}

fn apply_category(target: &mut String, value: Option<&str>) -> Result<(), ResourceError> {
    if let Some(value) = value {
        *target = normalize_resource_category(value)?;
    }
    Ok(())
}

fn trim_optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn apply_inheritance(target: &mut bool, value: Option<bool>) {
    if let Some(value) = value {
        *target = value;
    }
}

fn page_bounds(current: usize, size: usize, total: usize) -> (usize, usize, usize, usize) {
    let current = current.max(1);
    let size = size.clamp(1, 50);
    let start = current.saturating_sub(1).saturating_mul(size).min(total);
    let end = start.saturating_add(size).min(total);
    (current, size, start, end)
}
