impl ResourceRepository for SqliteResourceRepository {
    fn list_files(&mut self) -> Result<Vec<ResourceFileRecord>, ResourceError> {
        self.connection.call_read(
            move |connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT rf.workspace_code, rf.resource_code, rf.kind, rf.name, rf.description,
                        rf.file_name, rf.file_extension, rf.byte_size, rf.storage_locator, rf.allow_inheritance,
                        rf.revision, rf.created_at, rf.updated_at,
                        rf.category, rf.producer_kind, rf.producer_user_code, rf.producer_agent_code,
                        COALESCE(
                            NULLIF(rf.producer_project_code, ''),
                            (SELECT tr.project_code
                             FROM topic_references tr
                             WHERE tr.kind = 'Resource' AND tr.target_code = rf.resource_code
                             ORDER BY tr.reference_code
                             LIMIT 1)
                        ) AS resolved_project_code,
                        rf.producer_directory_code,
                        p.name AS project_name,
                        d.display_name AS directory_name,
                        COALESCE(
                            NULLIF(wiad.name, ''),
                            NULLIF(sar.name, ''),
                            NULLIF(json_extract(piac.config_json, '$.name'), '')
                        ) AS agent_name
                 FROM resource_files rf
                 LEFT JOIN projects p
                     ON p.project_code = COALESCE(
                         NULLIF(rf.producer_project_code, ''),
                         (SELECT tr.project_code
                          FROM topic_references tr
                          WHERE tr.kind = 'Resource' AND tr.target_code = rf.resource_code
                          ORDER BY tr.reference_code
                          LIMIT 1)
                     )
                 LEFT JOIN directories d
                     ON d.directory_code = rf.producer_directory_code
                 LEFT JOIN workspace_internal_agent_definitions wiad
                     ON wiad.workspace_code = rf.workspace_code
                    AND wiad.agent_code = rf.producer_agent_code
                 LEFT JOIN system_agent_registries sar
                     ON sar.agent_code = rf.producer_agent_code
                 LEFT JOIN platform_internal_agent_configs piac
                     ON piac.agent_code = rf.producer_agent_code
                 ORDER BY rf.workspace_code, rf.resource_code",
                    )
                    .map_err(storage_error)?;
                statement
                    .query_map([], file_from_row)
                    .map_err(storage_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(storage_error)
            },
            || ResourceError::StorageFailure,
        )
    }

    fn insert_file(&mut self, record: &ResourceFileRecord) -> Result<(), ResourceError> {
        let record = record.to_owned();
        self.connection.call(move |connection| {
            let record = &record;
        let transaction = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(&connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        claim_resource_code(
            &transaction,
            &record.workspace_code,
            &record.resource_code,
            record.kind.as_str(),
        )?;
        transaction
            .execute(
                "INSERT INTO resource_files (
                    workspace_code, resource_code, kind, name, description,
                    file_name, file_extension, byte_size, storage_locator, allow_inheritance,
                    revision, created_at, updated_at,
                    category, producer_kind, producer_user_code, producer_agent_code,
                    producer_project_code, producer_directory_code
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                params![
                    record.workspace_code,
                    record.resource_code,
                    record.kind.as_str(),
                    record.name,
                    record.description,
                    record.file_name,
                    record.file_extension,
                    record.byte_size as i64,
                    record.storage_locator,
                    bool_to_int(record.allow_inheritance),
                    record.revision as i64,
                    timestamp_to_millis(&record.created_at),
                    timestamp_to_millis(&record.updated_at),
                    record.category,
                    record
                        .provenance
                        .producer_kind
                        .map(|kind| kind.as_str())
                        .unwrap_or(""),
                    record.provenance.user_code,
                    record.provenance.agent_code,
                    record.provenance.project_code,
                    record.provenance.directory_code,
                ],
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)

        }, || ResourceError::StorageFailure)
    }

    fn update_file(&mut self, record: &ResourceFileRecord) -> Result<bool, ResourceError> {
        let record = record.to_owned();
        self.connection.call(
            move |connection| {
                let record = &record;
                let changed = connection
                    .execute(
                        "UPDATE resource_files
                 SET kind = ?3, name = ?4, description = ?5, category = ?6, file_name = ?7,
                     file_extension = ?8, byte_size = ?9, storage_locator = ?10,
                     allow_inheritance = ?11, updated_at = ?12, revision = revision + 1
                 WHERE workspace_code = ?1 AND resource_code = ?2 AND revision = ?13",
                        params![
                            record.workspace_code,
                            record.resource_code,
                            record.kind.as_str(),
                            record.name,
                            record.description,
                            record.category,
                            record.file_name,
                            record.file_extension,
                            record.byte_size as i64,
                            record.storage_locator,
                            bool_to_int(record.allow_inheritance),
                            timestamp_to_millis(&record.updated_at),
                            record.revision as i64,
                        ],
                    )
                    .map_err(storage_error)?;
                Ok(changed > 0)
            },
            || ResourceError::StorageFailure,
        )
    }

    fn delete_file(
        &mut self,
        workspace_code: &str,
        resource_code: &str,
        revision: u64,
    ) -> Result<bool, ResourceError> {
        let workspace_code = workspace_code.to_owned();
        let resource_code = resource_code.to_owned();
        self.connection.call(move |connection| {
            let workspace_code = &workspace_code;
            let resource_code = &resource_code;
        let transaction = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(&connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        let deleted = transaction
            .execute(
                "DELETE FROM resource_files
                 WHERE workspace_code = ?1 AND resource_code = ?2 AND revision = ?3",
                params![workspace_code, resource_code, revision as i64],
            )
            .map_err(storage_error)?;
        if deleted > 0 {
            release_resource_code(&transaction, workspace_code, resource_code)?;
        }
        transaction.commit().map_err(storage_error)?;
        Ok(deleted > 0)

        }, || ResourceError::StorageFailure)
    }

    fn resolve_directory_code_by_path(
        &mut self,
        workspace_code: &str,
        canonical_path: &str,
    ) -> Result<Option<String>, ResourceError> {
        let workspace_code = workspace_code.to_owned();
        let canonical_path = canonical_path.to_owned();
        self.connection.call_read(
            move |connection| {
                connection
                    .query_row(
                        "SELECT directory_code
                         FROM directories
                         WHERE workspace_code = ?1 AND canonical_path = ?2
                         ORDER BY archived ASC, directory_code ASC
                         LIMIT 1",
                        params![workspace_code, canonical_path],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(storage_error)
            },
            || ResourceError::StorageFailure,
        )
    }

    fn insert_chat_session_attachment(
        &mut self,
        record: &ChatSessionAttachmentRecord,
    ) -> Result<(), ResourceError> {
        let record = record.to_owned();
        self.connection.call(
            move |connection| {
                let record = &record;
                connection
                    .execute(
                        "INSERT INTO resource_chat_session_attachments (
                    workspace_code, session_code, attachment_code, file_name,
                    content_type, byte_size, storage_locator, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            record.workspace_code,
                            record.session_code,
                            record.attachment_code,
                            record.file_name,
                            record.content_type,
                            record.byte_size as i64,
                            record.storage_locator,
                            timestamp_to_millis(&record.created_at),
                        ],
                    )
                    .map_err(storage_error)?;
                Ok(())
            },
            || ResourceError::StorageFailure,
        )
    }

    fn get_chat_session_attachment(
        &mut self,
        workspace_code: &str,
        session_code: &str,
        attachment_code: &str,
    ) -> Result<ChatSessionAttachmentRecord, ResourceError> {
        let workspace_code = workspace_code.to_owned();
        let session_code = session_code.to_owned();
        let attachment_code = attachment_code.to_owned();
        self.connection.call(
            move |connection| {
                let workspace_code = &workspace_code;
                let session_code = &session_code;
                let attachment_code = &attachment_code;
                connection
                    .query_row(
                        "SELECT workspace_code, session_code, attachment_code, file_name,
                        content_type, byte_size, storage_locator, created_at
                 FROM resource_chat_session_attachments
                 WHERE workspace_code = ?1 AND session_code = ?2 AND attachment_code = ?3",
                        params![workspace_code, session_code, attachment_code],
                        chat_session_attachment_from_row,
                    )
                    .optional()
                    .map_err(storage_error)?
                    .ok_or(ResourceError::NotFound)
            },
            || ResourceError::StorageFailure,
        )
    }

    fn list_chat_session_attachments(
        &mut self,
        session_code: &str,
    ) -> Result<Vec<ChatSessionAttachmentRecord>, ResourceError> {
        let session_code = session_code.to_owned();
        self.connection.call(
            move |connection| {
                let session_code = &session_code;
                let mut statement = connection
                    .prepare(
                        "SELECT workspace_code, session_code, attachment_code, file_name,
                        content_type, byte_size, storage_locator, created_at
                 FROM resource_chat_session_attachments
                 WHERE session_code = ?1
                 ORDER BY created_at, id",
                    )
                    .map_err(storage_error)?;
                statement
                    .query_map([session_code], chat_session_attachment_from_row)
                    .map_err(storage_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(storage_error)
            },
            || ResourceError::StorageFailure,
        )
    }
}
