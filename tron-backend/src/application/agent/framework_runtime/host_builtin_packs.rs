//! Isolated capability-pack wrappers for built-in Web, Media, and PersonAI capabilities.
//! Each pack owns its own ToolProvider/Router plugins and unregisters cleanly when disabled.
use super::*;
use crate::application::model_provider::ModelProviderService;
use eliteforge_agent_capability_official_personai::{
    PersonAiAutoRouter, PersonAiConfig, PersonAiConnection, PersonAiTextGenerationAutoRouter,
    PersonAiToolProvider, personai_tool_catalog_with_categories,
};
use eliteforge_agent_official_plugin_tools_media::{
    MediaToolsConfig, MediaToolsPlugin, media_tool_catalog, media_tool_category,
};
use eliteforge_agent_official_plugin_tools_web::{
    WebFetchConfig, WebToolsPlugin, web_read_descriptor, web_tool_category,
};
use fw::ToolProvider;
use std::sync::Weak;

pub(super) const WEB_PACK_ID: &str = "framework.web";
pub(super) const WEB_PLUGIN_ID: &str = "framework.web.tools";
pub(super) const MEDIA_PACK_ID: &str = "framework.media";
pub(super) const MEDIA_PLUGIN_ID: &str = "framework.media.tools";
pub(super) const PERSONAI_PACK_ID: &str = "framework.personai";
pub(super) const PERSONAI_PLUGIN_ID: &str = "capability.personai";
pub(super) const PERSONAI_AUTO_ROUTERS_PLUGIN_ID: &str = "capability.personai.auto-routers";

#[derive(Default)]
pub(super) struct PersonAiState {
    providers: OnceCell<ModelProviderService>,
    connection: Mutex<Option<(String, Arc<PersonAiConnection>)>>,
}

impl FrameworkHost {
    pub(super) fn personai_providers(&self) -> Option<&ModelProviderService> {
        self.0.personai.providers.get()
    }

    pub fn bind_personai(&self, providers: ModelProviderService) -> Result<(), String> {
        providers.set_personai_pack_active(self.is_pack_active(PERSONAI_PACK_ID));
        self.0
            .personai
            .providers
            .set(providers)
            .map_err(|_| "PersonAI provider already bound".into())
    }

    pub(super) async fn close_personai_tools(&self) -> Result<(), String> {
        if let Some((_, connection)) = self.0.personai.connection.lock().await.take() {
            connection.close().await?;
        }
        Ok(())
    }

    async fn personai_connection(
        &self,
        scope: &str,
    ) -> Result<Arc<PersonAiConnection>, fw::ToolError> {
        self.ensure_open().map_err(failed)?;
        if !self.is_pack_active(PERSONAI_PACK_ID) {
            return Err(failed(
                "PersonAI capability pack is disabled or uninstalled",
            ));
        }
        let providers = self
            .0
            .personai
            .providers
            .get()
            .ok_or_else(|| failed("PersonAI credentials are not configured"))?;
        let mut cache = self.0.personai.connection.lock().await;
        let (identity, url, context) = providers
            .personai_tool_context(scope)
            .await
            .map_err(failed)?;
        if let Some((key, connection)) = cache
            .as_ref()
            .filter(|(key, connection)| key == &identity && !connection.is_closed())
        {
            let _ = key;
            return Ok(connection.clone());
        }
        if let Some((_, previous)) = cache.take() {
            previous.close().await.map_err(failed)?;
        }
        let connection = PersonAiConnection::connect(PersonAiConfig::new(url), context, None)
            .await
            .map_err(failed)?;
        *cache = Some((identity, connection.clone()));
        Ok(connection)
    }
}

fn failed(error: impl std::fmt::Display) -> fw::ToolError {
    fw::ToolError::Failed(error.to_string())
}

fn label_bindings(
    tools: Vec<fw::ToolBinding>,
    context: &AgentRunContext,
    plugin_id: &str,
    provider_id: &str,
    pack_id: &str,
    fallback_category: Option<fw::ToolCategory>,
) -> Vec<fw::ToolBinding> {
    tools
        .into_iter()
        .filter(|binding| context.is_tool_authorized(&binding.descriptor.call_name))
        .map(|mut binding| {
            binding.exposed = context
                .tools
                .iter()
                .any(|tool| tool.tool_name == binding.descriptor.call_name);
            if binding.category.is_none() {
                binding.category = fallback_category.clone();
            }
            binding.source = fw::ToolSource {
                provider_id: Some(provider_id.into()),
                plugin_id: Some(plugin_id.into()),
                pack_id: Some(pack_id.into()),
                adapter_id: None,
            };
            let domain = context
                .authorized_tools()
                .iter()
                .find(|tool| tool.tool_name == binding.descriptor.call_name)
                .and_then(|tool| tool.domain_code.clone())
                .or_else(|| {
                    crate::application::agent::BusinessToolCatalog::tool(
                        &binding.descriptor.id,
                        &context.locale,
                    )
                    .map(|record| record.domain_code)
                });
            super::super::tools::label_domain(binding, domain.as_deref())
        })
        .collect()
}

struct WebToolsProvider;

#[async_trait::async_trait]
impl fw::ToolProvider for WebToolsProvider {
    fn catalog_metadata(&self) -> Option<Vec<fw::ToolCatalogEntry>> {
        Some(vec![fw::ToolCatalogEntry {
            descriptor: web_read_descriptor(),
            domain_code: Some("web_search".into()),
            category: Some(web_tool_category()),
        }])
    }

    async fn lease(&self, run: &fw::RunContext) -> Result<fw::ToolLease, fw::AgentError> {
        if run
            .extensions
            .get::<super::super::external::ExternalExecution>()
            .is_some()
        {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let execution = HostExecution::from_extensions(&run.extensions)?;
        let context = execution.state.lock().await.context.clone();
        if !context.is_tool_authorized("web_read") {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let lease = WebToolsPlugin::new()
            .fetch(WebFetchConfig::unrestricted())
            .lease(run)
            .await?;
        run.own_resources(lease.resources);
        let tools = label_bindings(
            lease.tools,
            &context,
            WEB_PLUGIN_ID,
            "WebToolsPlugin",
            WEB_PACK_ID,
            Some(web_tool_category()),
        );
        Ok(fw::ToolLease::new(tools))
    }
}

pub(super) fn web_capability_pack() -> fw::CapabilityPackBuilder<()> {
    fw::CapabilityPackBuilder::new(WEB_PACK_ID, ()).plugin(fw::ToolProviderPlugin::from_arc(
        WEB_PLUGIN_ID,
        Arc::new(WebToolsProvider),
    ))
}

struct MediaToolsProvider;

#[async_trait::async_trait]
impl fw::ToolProvider for MediaToolsProvider {
    fn catalog_metadata(&self) -> Option<Vec<fw::ToolCatalogEntry>> {
        Some(
            media_tool_catalog()
                .into_iter()
                .map(|descriptor| fw::ToolCatalogEntry {
                    descriptor,
                    domain_code: Some("media".into()),
                    category: Some(media_tool_category()),
                })
                .collect(),
        )
    }

    async fn lease(&self, run: &fw::RunContext) -> Result<fw::ToolLease, fw::AgentError> {
        if run
            .extensions
            .get::<super::super::external::ExternalExecution>()
            .is_some()
        {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let execution = HostExecution::from_extensions(&run.extensions)?;
        let context = execution.state.lock().await.context.clone();
        if !["media_read_image", "media_read_pdf"]
            .iter()
            .any(|name| context.is_tool_authorized(name))
        {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let scope = crate::application::agent::business_tools::framework_local_scope(&context)
            .map_err(|e| fw::AgentError::ToolSetup(e.to_string()))?;
        let config = MediaToolsConfig::new(".")
            .with_filesystem_scope(scope)
            .with_image_token_estimate(crate::domain::agent::DEFAULT_IMAGE_FALLBACK_TOKENS);
        let lease = MediaToolsPlugin::new(config).lease(run).await?;
        run.own_resources(lease.resources);
        let tools = label_bindings(
            lease.tools,
            &context,
            MEDIA_PLUGIN_ID,
            "MediaToolsPlugin",
            MEDIA_PACK_ID,
            Some(media_tool_category()),
        );
        Ok(fw::ToolLease::new(tools))
    }
}

struct HostMediaScope;

#[async_trait::async_trait]
impl eliteforge_agent_official_plugin_tools_media::MediaScopeProvider for HostMediaScope {
    async fn scope(
        &self,
        run: &fw::RunContext,
    ) -> Option<eliteforge_agent_official_plugin_tools_local::FileSystemToolsConfig> {
        if run
            .extensions
            .get::<super::super::external::ExternalExecution>()
            .is_some()
        {
            return None;
        }
        let execution = HostExecution::from_extensions(&run.extensions).ok()?;
        let context = execution.state.lock().await.context.clone();
        if !context.is_tool_authorized("media_read_image") {
            return None;
        }
        crate::application::agent::business_tools::framework_local_scope(&context).ok()
    }
}

pub(super) fn media_capability_pack() -> fw::CapabilityPackBuilder<()> {
    let base_config = MediaToolsConfig::new(".")
        .with_image_token_estimate(crate::domain::agent::DEFAULT_IMAGE_FALLBACK_TOKENS);
    fw::CapabilityPackBuilder::new(MEDIA_PACK_ID, ())
        .plugin(fw::ToolProviderPlugin::from_arc(
            MEDIA_PLUGIN_ID,
            Arc::new(MediaToolsProvider),
        ))
        .plugin(
            eliteforge_agent_official_plugin_tools_media::scoped_local_media_resolver(
                base_config,
                Arc::new(HostMediaScope),
            ),
        )
}

struct PersonAiHostToolsProvider(Weak<Host>);

#[async_trait::async_trait]
impl fw::ToolProvider for PersonAiHostToolsProvider {
    fn catalog_metadata(&self) -> Option<Vec<fw::ToolCatalogEntry>> {
        Some(
            personai_tool_catalog_with_categories()
                .into_iter()
                .map(|(descriptor, category)| fw::ToolCatalogEntry {
                    descriptor,
                    domain_code: Some("media".into()),
                    category: Some(category),
                })
                .collect(),
        )
    }

    async fn lease(&self, run: &fw::RunContext) -> Result<fw::ToolLease, fw::AgentError> {
        if run
            .extensions
            .get::<super::super::external::ExternalExecution>()
            .is_some()
        {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let host = FrameworkHost(
            self.0
                .upgrade()
                .ok_or_else(|| fw::AgentError::ToolSetup("host closed".into()))?,
        );
        let execution = HostExecution::from_extensions(&run.extensions)?;
        let context = execution.state.lock().await.context.clone();
        let scope = host
            .0
            .personai
            .providers
            .get()
            .and_then(|p| p.sdk_model_authorization_scope().ok());
        let mut tools = Vec::new();
        for (descriptor, category) in personai_tool_catalog_with_categories()
            .into_iter()
            .filter(|(d, _)| context.is_tool_authorized(&d.call_name))
        {
            let mut binding = fw::ToolBinding::new(
                descriptor.clone(),
                PersonAiTool {
                    host: self.0.clone(),
                    scope: scope.clone(),
                    name: descriptor.call_name.clone(),
                },
            );
            binding.category = Some(category);
            tools.push(binding);
        }
        let tools = label_bindings(
            tools,
            &context,
            PERSONAI_PLUGIN_ID,
            "PersonAiToolProvider",
            PERSONAI_PACK_ID,
            None,
        );
        Ok(fw::ToolLease::new(tools))
    }
}

struct PersonAiTool {
    host: Weak<Host>,
    scope: Option<String>,
    name: String,
}

#[async_trait::async_trait]
impl fw::Tool for PersonAiTool {
    async fn call(
        &self,
        arguments: serde_json::Value,
        run: &fw::RunContext,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        let host = FrameworkHost(self.host.upgrade().ok_or_else(|| failed("host closed"))?);
        let scope = self
            .scope
            .as_deref()
            .ok_or_else(|| failed("Sign in to PersonAI before using remote tools"))?;
        let connection = host.personai_connection(scope).await?;
        let provider = PersonAiToolProvider::new(connection);
        let lease = provider.lease(run).await.map_err(failed)?;
        let tool = lease
            .tools
            .iter()
            .find(|tool| tool.descriptor.call_name == self.name)
            .ok_or_else(|| failed("PersonAI tool unavailable; sign in again"))?;
        let executor = tool.executor.clone();
        run.own_resources(lease.resources);
        executor.call(arguments, run).await
    }
}

pub(super) fn web_catalog_metadata() -> Vec<fw::ToolCatalogEntry> {
    WebToolsProvider.catalog_metadata().unwrap_or_default()
}

pub(super) fn media_catalog_metadata() -> Vec<fw::ToolCatalogEntry> {
    MediaToolsProvider.catalog_metadata().unwrap_or_default()
}

pub(super) fn personai_catalog_metadata() -> Vec<fw::ToolCatalogEntry> {
    PersonAiHostToolsProvider(Weak::new())
        .catalog_metadata()
        .unwrap_or_default()
}

pub(super) fn personai_capability_pack(host: Weak<Host>) -> fw::CapabilityPackBuilder<()> {
    let chat_policy = Arc::new(PersonAiAutoRouter {
        high_quality_only: true,
        prefer_responses: true,
        ..Default::default()
    });
    let auxiliary_policy = Arc::new(PersonAiAutoRouter {
        high_quality_only: false,
        prefer_responses: true,
        ..Default::default()
    });
    let routers = fw::AutoRouters {
        chat: Some(chat_policy),
        text_generation: Some(Arc::new(PersonAiTextGenerationAutoRouter)),
        embedding: Some(auxiliary_policy.clone()),
        multimodal_embedding: Some(auxiliary_policy.clone()),
        rerank: Some(auxiliary_policy),
        ..Default::default()
    };
    fw::CapabilityPackBuilder::new(PERSONAI_PACK_ID, ())
        .plugin(fw::ToolProviderPlugin::from_arc(
            PERSONAI_PLUGIN_ID,
            Arc::new(PersonAiHostToolsProvider(host)),
        ))
        .plugin(fw::NamedAutoRoutersPlugin::new(
            PERSONAI_AUTO_ROUTERS_PLUGIN_ID,
            routers,
        ))
}
