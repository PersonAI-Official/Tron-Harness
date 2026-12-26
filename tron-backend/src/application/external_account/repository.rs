//! SQLite persistence of external accounts and authorization sessions.
//!
//! The business database is opened through `SharedDatabase`, so the schema
//! from `migrations/nightly.sql`, the connection registry and the periodic
//! incremental vacuum all apply. Every mutation runs inside one immediate
//! transaction; no statement relies on a physical foreign key.

use rusqlite::{OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{
    adapters::outbound::persistence::sqlite::framework_storage::{
        BusinessTransaction, SharedDatabase, business_transaction,
    },
    domain::external_account::{
        CredentialsEncrypt, ExternalAccount, ExternalAccountAuthSession, ExternalAccountDraft,
        ExternalAccountIdentity, ExternalAccountProviderCredentialsRecord,
        ExternalAccountServiceError, ExternalAccountSessionStatus, ExternalAccountStatus,
        ExternalAccountStore,
    },
};

const ACCOUNT_COLUMNS: &str = "account_code, workspace_code, owner_user_code, account_kind, provider_id, \
     external_subject, display_label, is_default, status, granted_scopes_json, \
     credentials_encrypted, access_expires_at, last_error, created_at, updated_at";
const SESSION_COLUMNS: &str = "session_id, state_hash, workspace_code, owner_user_code, account_kind, \
     provider_id, target_account_code, redirect_uri, requested_scopes_json, ephemeral_encrypted, \
     status, result_account_code, error_message, expires_at, created_at, updated_at";

fn storage(error: rusqlite::Error) -> ExternalAccountServiceError {
    tracing::error!(%error, "external account storage failed");
    ExternalAccountServiceError::Storage
}

#[derive(Default, Serialize, Deserialize)]
struct ScopesPayload(Vec<String>);

fn encode_scopes(scopes: &[String]) -> String {
    serde_json::to_string(&ScopesPayload(scopes.to_vec())).unwrap_or_else(|_| "[]".into())
}

fn decode_scopes(json: &str) -> Vec<String> {
    serde_json::from_str::<ScopesPayload>(json)
        .map(|payload| payload.0)
        .unwrap_or_default()
}

fn row_account(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExternalAccount> {
    let status: String = row.get(8)?;
    Ok(ExternalAccount {
        account_code: row.get(0)?,
        workspace_code: row.get(1)?,
        owner_user_code: row.get(2)?,
        account_kind: row.get(3)?,
        provider_id: row.get(4)?,
        external_subject: row.get(5)?,
        display_label: row.get(6)?,
        is_default: row.get::<_, i64>(7)? != 0,
        status: ExternalAccountStatus::parse(&status)
            .unwrap_or(ExternalAccountStatus::AuthRequired),
        granted_scopes: decode_scopes(&row.get::<_, String>(9)?),
        credentials_encrypted: row.get(10)?,
        access_expires_at: row.get(11)?,
        last_error: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn row_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExternalAccountAuthSession> {
    let status: String = row.get(10)?;
    Ok(ExternalAccountAuthSession {
        session_id: row.get(0)?,
        state_hash: row.get(1)?,
        workspace_code: row.get(2)?,
        owner_user_code: row.get(3)?,
        account_kind: row.get(4)?,
        provider_id: row.get(5)?,
        target_account_code: row.get(6)?,
        redirect_uri: row.get(7)?,
        requested_scopes: decode_scopes(&row.get::<_, String>(8)?),
        ephemeral_encrypted: row.get(9)?,
        status: ExternalAccountSessionStatus::parse(&status)
            .unwrap_or(ExternalAccountSessionStatus::Expired),
        result_account_code: row.get(11)?,
        error_message: row.get(12)?,
        expires_at: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

/// Distinct, non-empty workspace scopes; the first entry has lookup priority.
fn scope_list(workspaces: &[String]) -> Vec<String> {
    let mut scopes = Vec::new();
    for workspace in workspaces {
        if !workspace.trim().is_empty() && !scopes.iter().any(|s| s == workspace) {
            scopes.push(workspace.clone());
        }
    }
    scopes
}

fn read_account(
    connection: &rusqlite::Connection,
    account_code: &str,
) -> Result<ExternalAccount, ExternalAccountServiceError> {
    connection
        .query_row(
            &format!("SELECT {ACCOUNT_COLUMNS} FROM external_accounts WHERE account_code = ?1"),
            [account_code],
            row_account,
        )
        .map_err(storage)
}

fn read_account_by_identity(
    connection: &rusqlite::Connection,
    identity: &ExternalAccountIdentity,
) -> Result<Option<ExternalAccount>, ExternalAccountServiceError> {
    connection
        .query_row(
            &format!(
                "SELECT {ACCOUNT_COLUMNS} FROM external_accounts
                 WHERE workspace_code = ?1 AND owner_user_code = ?2 AND account_kind = ?3
                   AND provider_id = ?4 AND external_subject = ?5"
            ),
            params![
                identity.workspace_code,
                identity.owner_user_code,
                identity.account_kind,
                identity.provider_id,
                identity.external_subject,
            ],
            row_account,
        )
        .optional()
        .map_err(storage)
}

/// Owned accounts inside `workspaces`. `filter` is appended with numbered
/// placeholders starting right after the workspace list and receives
/// `extra` values in the same order.
fn query_scoped_accounts(
    connection: &rusqlite::Connection,
    owner_user_code: &str,
    workspaces: &[String],
    filter: &str,
    extra: &[String],
) -> Result<Vec<ExternalAccount>, ExternalAccountServiceError> {
    if workspaces.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = workspaces
        .iter()
        .enumerate()
        .map(|(index, _)| format!("?{}", index + 2))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT {ACCOUNT_COLUMNS} FROM external_accounts
         WHERE owner_user_code = ?1 AND workspace_code IN ({placeholders}) {filter}"
    );
    let mut statement = connection.prepare(&sql).map_err(storage)?;
    let rows = statement
        .query_map(
            params_from_iter(
                std::iter::once(owner_user_code.to_owned())
                    .chain(workspaces.iter().cloned())
                    .chain(extra.iter().cloned()),
            ),
            row_account,
        )
        .map_err(storage)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(storage)
}

fn read_owned_account(
    connection: &rusqlite::Connection,
    owner_user_code: &str,
    workspaces: &[String],
    account_code: &str,
) -> Result<Option<ExternalAccount>, ExternalAccountServiceError> {
    let start = workspaces.len() + 2;
    let filter = format!("AND account_code = ?{start} ORDER BY created_at ASC LIMIT 1");
    Ok(query_scoped_accounts(
        connection,
        owner_user_code,
        workspaces,
        &filter,
        &[account_code.to_owned()],
    )?
    .into_iter()
    .next())
}

#[derive(Clone)]
pub struct SqliteExternalAccountStore {
    connection: SharedDatabase,
}

impl SqliteExternalAccountStore {
    pub fn open(database_url: &str) -> Result<Self, ExternalAccountServiceError> {
        Ok(Self {
            connection: SharedDatabase::open(database_url).map_err(storage)?,
        })
    }

    fn call<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut rusqlite::Connection) -> Result<T, ExternalAccountServiceError>
        + Send
        + 'static,
    ) -> Result<T, ExternalAccountServiceError> {
        self.connection
            .call(operation, || ExternalAccountServiceError::Storage)
    }

    fn transaction<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&BusinessTransaction<'_>) -> Result<T, ExternalAccountServiceError>
        + Send
        + 'static,
    ) -> Result<T, ExternalAccountServiceError> {
        self.connection.call(
            move |connection| {
                let transaction =
                    business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                        .map_err(storage)?;
                let result = operation(&transaction)?;
                transaction.commit().map_err(storage)?;
                Ok(result)
            },
            || ExternalAccountServiceError::Storage,
        )
    }
}

impl ExternalAccountStore for SqliteExternalAccountStore {
    fn list_accounts(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
    ) -> Result<Vec<ExternalAccount>, ExternalAccountServiceError> {
        let scopes = scope_list(workspaces);
        let owner_user_code = owner_user_code.to_owned();
        self.call(move |connection| {
            query_scoped_accounts(
                connection,
                &owner_user_code,
                &scopes,
                "ORDER BY is_default DESC, created_at ASC",
                &[],
            )
        })
    }

    fn find_account(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
        account_code: &str,
    ) -> Result<Option<ExternalAccount>, ExternalAccountServiceError> {
        let scopes = scope_list(workspaces);
        let owner_user_code = owner_user_code.to_owned();
        let account_code = account_code.to_owned();
        self.call(move |connection| {
            read_owned_account(connection, &owner_user_code, &scopes, &account_code)
        })
    }

    fn find_account_of_kind(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
        account_kind: &str,
    ) -> Result<Option<ExternalAccount>, ExternalAccountServiceError> {
        let scopes = scope_list(workspaces);
        if scopes.is_empty() {
            return Ok(None);
        }
        let owner_user_code = owner_user_code.to_owned();
        let account_kind = account_kind.to_owned();
        // Prefer the first scope (the run workspace) over later ones, then the
        // default account, then the oldest connection.
        let preferred = scopes[0].clone();
        let placeholders = scopes
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 3))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT {ACCOUNT_COLUMNS} FROM external_accounts
             WHERE owner_user_code = ?1 AND account_kind = ?2 AND workspace_code IN ({placeholders})
             ORDER BY CASE workspace_code WHEN ?{} THEN 0 ELSE 1 END, is_default DESC, created_at ASC
             LIMIT 1",
            scopes.len() + 3
        );
        let mut values = vec![owner_user_code, account_kind];
        values.extend(scopes);
        values.push(preferred);
        self.call(move |connection| {
            connection
                .query_row(&sql, params_from_iter(values), row_account)
                .optional()
                .map_err(storage)
        })
    }

    fn count_accounts_of_kind(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_kind: &str,
        account_code: &str,
    ) -> Result<i64, ExternalAccountServiceError> {
        let owner_user_code = owner_user_code.to_owned();
        let workspace_code = workspace_code.to_owned();
        let account_kind = account_kind.to_owned();
        let account_code = account_code.to_owned();
        self.call(move |connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) FROM external_accounts
                     WHERE owner_user_code = ?1 AND workspace_code = ?2 AND account_kind = ?3
                       AND account_code != ?4",
                    params![owner_user_code, workspace_code, account_kind, account_code],
                    |row| row.get(0),
                )
                .map_err(storage)
        })
    }

    fn insert_session(
        &self,
        session: &ExternalAccountAuthSession,
    ) -> Result<(), ExternalAccountServiceError> {
        let session = session.clone();
        self.call(move |connection| {
            connection
                .execute(
                    &format!(
                        "INSERT INTO external_account_auth_sessions({SESSION_COLUMNS})
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
                    ),
                    params![
                        session.session_id,
                        session.state_hash,
                        session.workspace_code,
                        session.owner_user_code,
                        session.account_kind,
                        session.provider_id,
                        session.target_account_code,
                        session.redirect_uri,
                        encode_scopes(&session.requested_scopes),
                        session.ephemeral_encrypted,
                        session.status.storage_value(),
                        session.result_account_code,
                        session.error_message,
                        session.expires_at,
                        session.created_at,
                        session.updated_at,
                    ],
                )
                .map_err(storage)?;
            Ok(())
        })
    }

    fn consume_session(
        &self,
        state_hash: &str,
        now: i64,
    ) -> Result<ExternalAccountAuthSession, ExternalAccountServiceError> {
        let state_hash = state_hash.to_owned();
        self.transaction(move |transaction| {
            let Some(mut session) = transaction
                .query_row(
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM external_account_auth_sessions WHERE state_hash = ?1"
                    ),
                    [&state_hash],
                    row_session,
                )
                .optional()
                .map_err(storage)?
            else {
                // Unknown states read like replays so the caller learns nothing
                // about other sessions.
                return Err(ExternalAccountServiceError::SessionRejected);
            };
            if session.status != ExternalAccountSessionStatus::Pending {
                return Err(match session.status {
                    ExternalAccountSessionStatus::Expired => {
                        ExternalAccountServiceError::SessionExpired
                    }
                    _ => ExternalAccountServiceError::SessionRejected,
                });
            }
            if session.expires_at <= now {
                transaction
                    .execute(
                        "UPDATE external_account_auth_sessions
                         SET status = 'EXPIRED', ephemeral_encrypted = NULL, updated_at = ?2
                         WHERE session_id = ?1",
                        params![session.session_id, now],
                    )
                    .map_err(storage)?;
                return Err(ExternalAccountServiceError::SessionExpired);
            }
            let changed = transaction
                .execute(
                    "UPDATE external_account_auth_sessions
                     SET status = 'CONSUMING', updated_at = ?2
                     WHERE session_id = ?1 AND status = 'PENDING'",
                    params![session.session_id, now],
                )
                .map_err(storage)?;
            if changed != 1 {
                return Err(ExternalAccountServiceError::SessionRejected);
            }
            session.status = ExternalAccountSessionStatus::Consuming;
            session.updated_at = now;
            Ok(session)
        })
    }

    fn find_session(
        &self,
        session_id: &str,
    ) -> Result<Option<ExternalAccountAuthSession>, ExternalAccountServiceError> {
        let session_id = session_id.to_owned();
        self.call(move |connection| {
            connection
                .query_row(
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM external_account_auth_sessions WHERE session_id = ?1"
                    ),
                    [session_id],
                    row_session,
                )
                .optional()
                .map_err(storage)
        })
    }

    fn fail_session(
        &self,
        session_id: &str,
        message: &str,
        now: i64,
    ) -> Result<(), ExternalAccountServiceError> {
        let session_id = session_id.to_owned();
        let message = message.to_owned();
        self.call(move |connection| {
            connection
                .execute(
                    "UPDATE external_account_auth_sessions
                     SET status = 'FAILED', error_message = ?2, ephemeral_encrypted = NULL, updated_at = ?3
                     WHERE session_id = ?1",
                    params![session_id, message, now],
                )
                .map_err(storage)?;
            Ok(())
        })
    }

    fn complete_session(
        &self,
        session: &ExternalAccountAuthSession,
        draft: &ExternalAccountDraft,
        new_account_code: &str,
        encrypt: CredentialsEncrypt,
        now: i64,
    ) -> Result<ExternalAccount, ExternalAccountServiceError> {
        let session = session.clone();
        let draft = draft.clone();
        let new_account_code = new_account_code.to_owned();
        self.transaction(move |transaction| {
            let existing = read_account_by_identity(transaction, &draft.identity)?;
            let mut granted_scopes = existing
                .as_ref()
                .map(|account| account.granted_scopes.clone())
                .unwrap_or_default();
            for scope in &draft.granted_scopes {
                if !granted_scopes.contains(scope) {
                    granted_scopes.push(scope.clone());
                }
            }
            // The first account of a kind becomes the default; a re-authorized
            // record keeps whatever default state it had.
            let is_default = match &existing {
                Some(account) => account.is_default,
                None => {
                    let siblings = transaction
                        .query_row(
                            "SELECT COUNT(*) FROM external_accounts
                             WHERE owner_user_code = ?1 AND workspace_code = ?2 AND account_kind = ?3",
                            params![
                                draft.identity.owner_user_code,
                                draft.identity.workspace_code,
                                draft.identity.account_kind
                            ],
                            |row| row.get::<_, i64>(0),
                        )
                        .map_err(storage)?;
                    siblings == 0
                }
            };
            let resolved = ExternalAccount {
                account_code: existing
                    .as_ref()
                    .map(|account| account.account_code.clone())
                    .unwrap_or(new_account_code),
                workspace_code: draft.identity.workspace_code.clone(),
                owner_user_code: draft.identity.owner_user_code.clone(),
                account_kind: draft.identity.account_kind.clone(),
                provider_id: draft.identity.provider_id.clone(),
                external_subject: draft.identity.external_subject.clone(),
                display_label: draft.display_label.clone(),
                is_default,
                status: ExternalAccountStatus::Connected,
                granted_scopes,
                // The encrypting closure reads the previous refresh token of
                // a re-authorized record; the INSERT below only uses the
                // ciphertext the closure returns.
                credentials_encrypted: existing
                    .as_ref()
                    .and_then(|account| account.credentials_encrypted.clone()),
                access_expires_at: None,
                last_error: None,
                created_at: existing.as_ref().map(|account| account.created_at).unwrap_or(now),
                updated_at: now,
            };
            let (credentials_encrypted, access_expires_at) = encrypt(&resolved)?;
            transaction
                .execute(
                    &format!(
                        "INSERT INTO external_accounts({ACCOUNT_COLUMNS})
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                         ON CONFLICT(workspace_code, owner_user_code, account_kind, provider_id, external_subject)
                         DO UPDATE SET
                            display_label = excluded.display_label,
                            is_default = excluded.is_default,
                            status = excluded.status,
                            granted_scopes_json = excluded.granted_scopes_json,
                            credentials_encrypted = excluded.credentials_encrypted,
                            access_expires_at = excluded.access_expires_at,
                            last_error = NULL,
                            updated_at = excluded.updated_at"
                    ),
                    params![
                        resolved.account_code,
                        resolved.workspace_code,
                        resolved.owner_user_code,
                        resolved.account_kind,
                        resolved.provider_id,
                        resolved.external_subject,
                        resolved.display_label,
                        i64::from(resolved.is_default),
                        resolved.status.storage_value(),
                        encode_scopes(&resolved.granted_scopes),
                        credentials_encrypted,
                        access_expires_at,
                        Option::<String>::None,
                        resolved.created_at,
                        now,
                    ],
                )
                .map_err(storage)?;
            transaction
                .execute(
                    "UPDATE external_account_auth_sessions
                     SET status = 'COMPLETED', result_account_code = ?2, ephemeral_encrypted = NULL,
                         error_message = NULL, updated_at = ?3
                     WHERE session_id = ?1",
                    params![session.session_id, resolved.account_code, now],
                )
                .map_err(storage)?;
            read_account(transaction, &resolved.account_code)
        })
    }

    fn set_default(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_code: &str,
        now: i64,
    ) -> Result<ExternalAccount, ExternalAccountServiceError> {
        let owner_user_code = owner_user_code.to_owned();
        let workspace_code = workspace_code.to_owned();
        let account_code = account_code.to_owned();
        self.transaction(move |transaction| {
            let scopes = scope_list(&[workspace_code]);
            let Some(account) =
                read_owned_account(transaction, &owner_user_code, &scopes, &account_code)?
            else {
                return Err(ExternalAccountServiceError::AccountNotFound);
            };
            transaction
                .execute(
                    "UPDATE external_accounts SET is_default = 0, updated_at = ?4
                     WHERE owner_user_code = ?1 AND workspace_code = ?2 AND account_kind = ?3
                       AND account_code != ?5",
                    params![
                        owner_user_code,
                        account.workspace_code,
                        account.account_kind,
                        now,
                        account.account_code
                    ],
                )
                .map_err(storage)?;
            transaction
                .execute(
                    "UPDATE external_accounts SET is_default = 1, updated_at = ?2 WHERE account_code = ?1",
                    params![account.account_code, now],
                )
                .map_err(storage)?;
            read_account(transaction, &account.account_code)
        })
    }

    fn delete_account(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_code: &str,
    ) -> Result<ExternalAccount, ExternalAccountServiceError> {
        let owner_user_code = owner_user_code.to_owned();
        let workspace_code = workspace_code.to_owned();
        let account_code = account_code.to_owned();
        self.transaction(move |transaction| {
            let scopes = scope_list(&[workspace_code]);
            let Some(account) =
                read_owned_account(transaction, &owner_user_code, &scopes, &account_code)?
            else {
                return Err(ExternalAccountServiceError::AccountNotFound);
            };
            transaction
                .execute(
                    "DELETE FROM external_accounts WHERE account_code = ?1",
                    [&account.account_code],
                )
                .map_err(storage)?;
            Ok(account)
        })
    }

    fn compare_and_swap_credentials(
        &self,
        account_code: &str,
        expected_encrypted: Option<&str>,
        credentials_encrypted: &str,
        access_expires_at: Option<i64>,
        granted_scopes: &[String],
        now: i64,
    ) -> Result<bool, ExternalAccountServiceError> {
        let account_code = account_code.to_owned();
        let expected_encrypted = expected_encrypted.map(str::to_owned);
        let credentials_encrypted = credentials_encrypted.to_owned();
        let granted_scopes = granted_scopes.to_vec();
        self.transaction(move |transaction| {
            let current: Option<String> = transaction
                .query_row(
                    "SELECT credentials_encrypted FROM external_accounts WHERE account_code = ?1",
                    [&account_code],
                    |row| row.get(0),
                )
                .optional()
                .map_err(storage)?
                .flatten();
            // Another request rotated the token while this one was in flight.
            if current != expected_encrypted {
                return Ok(false);
            }
            transaction
                .execute(
                    "UPDATE external_accounts
                     SET credentials_encrypted = ?2, access_expires_at = ?3, granted_scopes_json = ?4,
                         status = 'CONNECTED', last_error = NULL, updated_at = ?5
                     WHERE account_code = ?1",
                    params![
                        account_code,
                        credentials_encrypted,
                        access_expires_at,
                        encode_scopes(&granted_scopes),
                        now
                    ],
                )
                .map_err(storage)?;
            Ok(true)
        })
    }

    fn mark_account_status(
        &self,
        account_code: &str,
        status: ExternalAccountStatus,
        last_error: Option<&str>,
        now: i64,
    ) -> Result<(), ExternalAccountServiceError> {
        let account_code = account_code.to_owned();
        let last_error = last_error.map(str::to_owned);
        self.call(move |connection| {
            connection
                .execute(
                    "UPDATE external_accounts SET status = ?2, last_error = ?3, updated_at = ?4
                     WHERE account_code = ?1",
                    params![account_code, status.storage_value(), last_error, now],
                )
                .map_err(storage)?;
            Ok(())
        })
    }

    fn prune_sessions(&self, before: i64) -> Result<usize, ExternalAccountServiceError> {
        self.call(move |connection| {
            connection
                .execute(
                    "DELETE FROM external_account_auth_sessions
                     WHERE status IN ('COMPLETED', 'FAILED', 'EXPIRED') AND updated_at < ?1",
                    [before],
                )
                .map_err(storage)
        })
    }

    fn list_provider_credentials(
        &self,
    ) -> Result<Vec<ExternalAccountProviderCredentialsRecord>, ExternalAccountServiceError> {
        self.call(move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT provider_id, client_id, client_secret_encrypted, updated_at
                     FROM external_account_provider_credentials
                     ORDER BY provider_id ASC",
                )
                .map_err(storage)?;
            let rows = statement
                .query_map([], |row| {
                    Ok(ExternalAccountProviderCredentialsRecord {
                        provider_id: row.get(0)?,
                        client_id: row.get(1)?,
                        client_secret_encrypted: row.get(2)?,
                        updated_at: row.get(3)?,
                    })
                })
                .map_err(storage)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(storage)
        })
    }

    fn find_provider_credentials(
        &self,
        provider_id: &str,
    ) -> Result<Option<ExternalAccountProviderCredentialsRecord>, ExternalAccountServiceError> {
        let provider_id = provider_id.to_owned();
        self.call(move |connection| {
            connection
                .query_row(
                    "SELECT provider_id, client_id, client_secret_encrypted, updated_at
                     FROM external_account_provider_credentials
                     WHERE provider_id = ?1",
                    [provider_id],
                    |row| {
                        Ok(ExternalAccountProviderCredentialsRecord {
                            provider_id: row.get(0)?,
                            client_id: row.get(1)?,
                            client_secret_encrypted: row.get(2)?,
                            updated_at: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map_err(storage)
        })
    }

    fn upsert_provider_credentials(
        &self,
        record: &ExternalAccountProviderCredentialsRecord,
    ) -> Result<(), ExternalAccountServiceError> {
        let record = record.clone();
        self.call(move |connection| {
            connection
                .execute(
                    "INSERT INTO external_account_provider_credentials
                     (provider_id, client_id, client_secret_encrypted, updated_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(provider_id) DO UPDATE SET
                         client_id = excluded.client_id,
                         client_secret_encrypted = excluded.client_secret_encrypted,
                         updated_at = excluded.updated_at",
                    params![
                        record.provider_id,
                        record.client_id,
                        record.client_secret_encrypted,
                        record.updated_at,
                    ],
                )
                .map_err(storage)?;
            Ok(())
        })
    }

    fn delete_provider_credentials(
        &self,
        provider_id: &str,
    ) -> Result<bool, ExternalAccountServiceError> {
        let provider_id = provider_id.to_owned();
        self.call(move |connection| {
            let deleted = connection
                .execute(
                    "DELETE FROM external_account_provider_credentials WHERE provider_id = ?1",
                    [provider_id],
                )
                .map_err(storage)?;
            Ok(deleted > 0)
        })
    }
}
