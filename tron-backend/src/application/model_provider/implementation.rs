use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use chrono::DateTime;
use crab_serverapi::{
    AuthorizedClientApi, AuthorizedClientContext, ServerApiError,
    auth::{AccountClient, LoginClient, SessionRequest},
    gateway::{ChatCompletionsClient, ProtocolType, QualityType},
    multimedia::MultimediaClient,
};
use reqwest::Method;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;


use url::Url;

mod chat_auto_routes;
mod configured_providers;
pub use configured_providers::{
    ApplicationErrorDescriptor, ConfiguredProviderCommand,
    configured_provider_preset_not_found_descriptor, validate_provider_connection,
};
mod person_ai_services;
mod person_ai_tools;
mod route_sources;
mod sdk_models;

use crate::{
    application::{
        model::RuntimeModelConfig,
        variable::VariableCipher,
    },
    domain::{
        agent::{AgentModelConfig, AgentModelProtocol},
        model::{ModelError, ModelProtocol, ModelType},
        model_provider::{
            ModelProviderCode, ModelSelection, ModelSelectionKind, ProviderAccountBalanceView,
            ProviderCatalogModelStatus, ProviderCatalogModelType, ProviderCatalogModelView,
            ProviderConnectionStatus, ProviderConnectionView, ProviderModelQuality,
            ProviderModelRunSnapshotView, ProviderModelSelectOption, ProviderRouteCode,
            ProviderSyncRunView, ProviderSyncStatus,
        },
    },
};

const PERSON_AI_DEFAULT_SERVER_BASE_URL: &str = "https://personai.chat/person-ai-index";
const PERSON_AI_CLIENT_NAME: &str = "Tron";
const PERSON_AI_PRODUCT_CODE: &str = "tron";
const PERSON_AI_PRODUCT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Preview builds use the `0.x` version line. PersonAI enforces a minimum
/// `X-Product-Version`, so a `0.x` preview version is rejected by the gateway
/// even though it contains the current provider integration. Report a
/// compatible product version for those builds instead.
const PERSON_AI_NIGHTLY_PRODUCT_VERSION: &str = "1.2.0";
const PROVIDER_RUNTIME_PREFIX: &str = "PERSON_AI:";
const PERSON_AI_RERANK_PREFIX: &str = "PERSON_AI:RERANK:";
const PERSON_AI_EMBEDDING_PREFIX: &str = "PERSON_AI:EMBEDDING:";
const TOKEN_REFRESH_LEAD_MILLIS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_PROVIDER_SYNC_RUNS: i64 = 10;

fn person_ai_product_version() -> &'static str {
    if PERSON_AI_PRODUCT_VERSION.starts_with("0.") {
        PERSON_AI_NIGHTLY_PRODUCT_VERSION
    } else {
        PERSON_AI_PRODUCT_VERSION
    }
}

#[derive(Clone)]
pub struct ModelProviderService {
    local_profile_id: String,
    auto_routers: eliteforge_agent_core::AutoRouters,
    model_executor: Arc<eliteforge_agent_framework::ModelClient>,
    model_attempt_salt: Arc<String>,
    connection: crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase,
    token_refresh_lock: Arc<tokio::sync::Mutex<()>>,
    heartbeat: Arc<tokio::sync::Notify>,
    embedding_route_counter: Arc<AtomicU64>,
    device_id: String,
    cipher: Arc<dyn VariableCipher>,
    adapters: Arc<HashMap<ModelProviderCode, Arc<dyn ModelProviderAdapter>>>,
    personai_pack_active: Arc<std::sync::atomic::AtomicBool>,
}

impl ModelProviderService {
    pub fn set_personai_pack_active(&self, active: bool) {
        self.personai_pack_active
            .store(active, std::sync::atomic::Ordering::Release);
    }

    pub fn is_personai_pack_active(&self) -> bool {
        self.personai_pack_active
            .load(std::sync::atomic::Ordering::Acquire)
    }
}

#[derive(Debug, Clone)]
struct ProviderConnectionRow {
    provider_code: ModelProviderCode,
    person_ai_user_id: Option<String>,
    person_ai_username: Option<String>,
    server_base_url: String,
    status: ProviderConnectionStatus,
    credentials_encrypted: Option<String>,
    authorized_at: Option<i64>,
    authorization_expires_at: Option<i64>,
    last_sync_at: Option<i64>,
    last_error: Option<String>,
    updated_at: i64,
}

#[derive(Debug, Clone)]
struct ProviderAuthorizationSessionRow {
    session_id: String,
    provider_code: ModelProviderCode,
    server_base_url: String,
    login_url: String,
    status: String,
    expires_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

impl ProviderAuthorizationSessionRow {
    fn to_view(&self) -> ProviderAuthorizationSessionView {
        ProviderAuthorizationSessionView {
            provider_code: self.provider_code,
            session_id: self.session_id.clone(),
            login_url: self.login_url.clone(),
            status: self.status.clone(),
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

mod contracts;
pub use contracts::*;

mod adapter;
pub use adapter::*;

mod schema;
use schema::*;

mod runtime;
use runtime::*;

mod storage_read;
use storage_read::*;

mod storage_write;
use storage_write::*;

mod utilities;
use utilities::*;
mod authorization;
mod auto_selection;
mod credentials;
mod encryption_keys;
mod lifecycle;
mod selection;
mod snapshots;
mod sync;
