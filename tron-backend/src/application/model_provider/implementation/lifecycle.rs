use super::*;

impl ModelProviderService {
    pub fn connect(
        database_url: &str,
        cipher: Arc<dyn VariableCipher>,
        profile_id: &str,
    ) -> Result<Self, ModelProviderError> {
        let connection=crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase::open(database_url).map_err(|_|ModelProviderError::Storage)?;
        let device_id=connection.call(move |connection| {
        trim_provider_sync_runs(&connection, ModelProviderCode::PersonAi)?;
        let saved_device_id = connection
            .query_row(
                "SELECT device_id FROM person_ai_device_identity WHERE singleton_id = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|_| ModelProviderError::Storage)?;
        let device_id = match saved_device_id {
            Some(device_id) => device_id,
            None => {
                let device_id = crab_serverapi::detect_device_id();
                connection
                    .execute(
                    "INSERT INTO person_ai_device_identity(singleton_id, device_id) VALUES (1, ?1) ON CONFLICT DO NOTHING",
                    [&device_id],
                    )
                    .map_err(|_| ModelProviderError::Storage)?;
                device_id
            }
        };
        Ok(device_id)
        },||ModelProviderError::Storage)?;
        let adapter: Arc<dyn ModelProviderAdapter> = Arc::new(PersonAiAdapter);
        let mut adapters = HashMap::new();
        adapters.insert(adapter.code(), adapter);
        Ok(Self {
            local_profile_id: profile_id.to_owned(),
            auto_routers: auto_selection::default_auto_routers(),
            model_executor: Default::default(),
            model_attempt_salt: Arc::new(eliteforge_agent_core::RunId::new_v4().to_string()),
            connection,
            token_refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
            heartbeat: Default::default(),
            embedding_route_counter: Arc::new(AtomicU64::new(0)),
            device_id,
            cipher,
            adapters: Arc::new(adapters),
            personai_pack_active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        })
    }

    pub(super) async fn fetch_catalog_snapshot(
        &self,
        provider_code: ModelProviderCode,
        credentials: &ProviderCredentials,
    ) -> Result<
        (
            Vec<ExternalCatalogModel>,
            Vec<ExternalMultimediaCatalogModel>,
        ),
        ModelProviderError,
    > {
        let adapter = self.adapter(provider_code)?;
        let chat_models = adapter.list_chat_models(credentials).await?;
        let multimedia_models = adapter.list_multimedia_models(credentials).await?;
        Ok((chat_models, multimedia_models))
    }

    pub fn list_connections(&self) -> Result<Vec<ProviderConnectionView>, ModelProviderError> {
        let this = self.clone();
        this.connection.clone().call(
            move |connection| {
                let existing = read_connection(&connection, ModelProviderCode::PersonAi)?;
                Ok(vec![connection_view(
                    existing,
                    catalog_model_count(&connection, ModelProviderCode::PersonAi)?,
                )])
            },
            || ModelProviderError::Storage,
        )
    }

    pub fn wake_heartbeat(&self) {
        self.heartbeat.notify_one();
    }

    pub async fn heartbeat_active_profile(&self) -> Result<(), ModelProviderError> {
        if !self.is_personai_pack_active() {
            return Err(ModelProviderError::ConnectionNotReady);
        }
        let credentials = self.active_credentials(ModelProviderCode::PersonAi).await?;
        let account = AccountClient::new(credentials.server_base_url.clone())
            .map_err(|_| ModelProviderError::InvalidServerBaseUrl)?;
        match account.heartbeat(&credentials.context()).await {
            Ok(()) => Ok(()),
            Err(ServerApiError::DeviceUnbound) => {
                self.clear_credentials_after_device_unbound()?;
                Err(ModelProviderError::DeviceUnbound)
            }
            Err(error) => Err(server_api_error(error)),
        }
    }

    pub fn start_person_ai_heartbeat(&self) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let service = self.clone();
        handle.spawn(async move {
            loop {
                if !service.is_personai_pack_active()
                    || !service
                        .get_connection(ModelProviderCode::PersonAi)
                        .is_ok_and(|c| {
                            matches!(
                                c.status,
                                ProviderConnectionStatus::Connected
                                    | ProviderConnectionStatus::Degraded
                            )
                        })
                {
                    service.heartbeat.notified().await;
                    continue;
                }
                if let Err(error) = service.heartbeat_active_profile().await {
                    tracing::warn!(%error,"PersonAI heartbeat failed");
                }
                tokio::select! {
                    _=service.heartbeat.notified()=>{},
                    _=tokio::time::sleep(std::time::Duration::from_secs(300))=>{},
                }
            }
        });
    }

    pub fn get_connection(
        &self,
        provider_code: ModelProviderCode,
    ) -> Result<ProviderConnectionView, ModelProviderError> {
        let this = self.clone();
        let worker_provider_code = provider_code.clone();
        this.connection.clone().call(
            move |connection| {
                let provider_code = worker_provider_code;
                let row = read_connection(&connection, provider_code)?;
                Ok(connection_view(
                    row,
                    catalog_model_count(&connection, provider_code)?,
                ))
            },
            || ModelProviderError::Storage,
        )
    }

    pub async fn get_account_balance(
        &self,
        provider_code: ModelProviderCode,
    ) -> Result<ProviderAccountBalanceView, ModelProviderError> {
        let credentials = self.active_credentials(provider_code).await?;
        match provider_code {
            ModelProviderCode::PersonAi => {
                let client = AuthorizedClientApi::new(credentials.server_base_url.clone())
                    .map_err(|_| ModelProviderError::InvalidServerBaseUrl)?;
                let context = credentials.context();
                let request = client
                    .new_gateway_request(Method::GET, "/account/info", &context)
                    .map_err(server_api_error)?;
                let response = client
                    .execute_for_raw_json(request, Some(&context), "获取账户信息")
                    .await
                    .map_err(|error| {
                        tracing::error!(
                            "[person-ai] account profile request failed: {}",
                            account_info_error_kind(&error)
                        );
                        let mapped = account_info_error(error);
                        self.mark_auth_required_after_rejected_credentials(&mapped);
                        mapped
                    })?;
                parse_person_ai_account_info(response)
            }
        }
    }

    pub fn list_catalog_models(
        &self,
        provider_code: ModelProviderCode,
    ) -> Result<Vec<ProviderCatalogModelView>, ModelProviderError> {
        let this = self.clone();
        let worker_provider_code = provider_code.clone();
        this.connection.clone().call(
            move |connection| {
                let provider_code = worker_provider_code;
                read_catalog_models(&connection, provider_code)
            },
            || ModelProviderError::Storage,
        )
    }

    pub fn list_sync_runs(
        &self,
        provider_code: ModelProviderCode,
    ) -> Result<Vec<ProviderSyncRunView>, ModelProviderError> {
        let this = self.clone();
        let worker_provider_code = provider_code.clone();
        this.connection.clone().call(
            move |connection| {
                let provider_code = worker_provider_code;
                read_sync_runs(&connection, provider_code)
            },
            || ModelProviderError::Storage,
        )
    }

    pub fn get_run_snapshot(
        &self,
        run_code: &str,
    ) -> Result<Option<ProviderModelRunSnapshotView>, ModelProviderError> {
        let this = self.clone();
        let worker_run_code = run_code.to_owned();
        this.connection.clone().call(
            move |connection| {
                let run_code = &worker_run_code;
                read_run_snapshot(&connection, run_code)
            },
            || ModelProviderError::Storage,
        )
    }

    pub fn get_authorization_session(
        &self,
        session_id: &str,
    ) -> Result<ProviderAuthorizationSessionView, ModelProviderError> {
        let this = self.clone();
        let worker_session_id = session_id.to_owned();
        this.connection.clone().call(
            move |connection| {
                let session_id = &worker_session_id;
                Ok(read_authorization_session(&connection, session_id)?.to_view())
            },
            || ModelProviderError::Storage,
        )
    }
}
