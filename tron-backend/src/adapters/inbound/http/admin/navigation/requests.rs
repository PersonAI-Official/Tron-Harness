mod request {
    use super::*;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LocalizedTextRequest {
        #[serde(rename = "zh-CN")]
        pub zh_cn: String,
        #[serde(rename = "en-US")]
        pub en_us: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    pub enum MenuTypeRequest {
        Group,
        Internal,
        ExternalLink,
        Widget,
        PackPage,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    pub enum MenuSourceRequest {
        BuiltIn,
        Custom,
        CapabilityPack,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    pub enum MenuChildDisplayRequest {
        Inline,
        Flyout,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DomainQueryRequest {
        pub current: i64,
        pub size: i64,
        pub keyword: String,
        pub enabled: Option<bool>,
    }

    #[derive(Debug, Clone, Copy, Default, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    pub enum DomainMainAgentPromptModeRequest {
        #[default]
        Inherit,
        Append,
        Override,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CreateDomainRequest {
        pub name: LocalizedTextRequest,
        pub description: LocalizedTextRequest,
        pub enabled: bool,
        pub is_default: bool,
        #[serde(default)]
        pub main_agent_prompt_mode: DomainMainAgentPromptModeRequest,
        #[serde(default)]
        pub main_agent_prompt: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UpdateDomainRequest {
        pub name: LocalizedTextRequest,
        pub description: LocalizedTextRequest,
        pub enabled: bool,
        pub is_default: bool,
        pub position: i64,
        #[serde(default)]
        pub main_agent_prompt_mode: DomainMainAgentPromptModeRequest,
        #[serde(default)]
        pub main_agent_prompt: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct MenuQueryRequest {
        pub current: i64,
        pub size: i64,
        pub keyword: String,
        pub source: Option<MenuSourceRequest>,
        pub menu_type: Option<MenuTypeRequest>,
        pub enabled: Option<bool>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CreateMenuRequest {
        pub menu_code: String,
        pub menu_type: MenuTypeRequest,
        pub translations: LocalizedTextRequest,
        pub description: LocalizedTextRequest,
        pub page_code: Option<String>,
        pub url: Option<String>,
        pub icon: Option<String>,
        pub enabled: bool,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UpdateMenuRequest {
        pub menu_type: MenuTypeRequest,
        pub translations: LocalizedTextRequest,
        pub description: LocalizedTextRequest,
        pub page_code: Option<String>,
        pub url: Option<String>,
        pub icon: Option<String>,
        pub enabled: bool,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AddMenuItemRequest {
        pub menu_code: String,
        pub parent_menu_code: Option<String>,
        pub position: i64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UpdateMenuItemRequest {
        pub parent_menu_code: Option<String>,
        pub position: i64,
        pub child_display: Option<MenuChildDisplayRequest>,
        pub pinned_top_count: Option<i64>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UpdateMenuTreePinnedTopRequest {
        pub pinned_top_count: i64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CopyMenuTreeRequest {
        #[serde(alias = "sourceDomainCode")]
        pub source_tree_code: String,
        pub source_menu_code: Option<String>,
        pub target_parent_menu_code: Option<String>,
        pub position: i64,
    }

    impl From<MenuTypeRequest> for MenuType {
        fn from(value: MenuTypeRequest) -> Self {
            match value {
                MenuTypeRequest::Group => Self::Group,
                MenuTypeRequest::Internal => Self::Internal,
                MenuTypeRequest::ExternalLink => Self::ExternalLink,
                MenuTypeRequest::Widget => Self::Widget,
                MenuTypeRequest::PackPage => Self::PackPage,
            }
        }
    }

    impl From<MenuSourceRequest> for MenuSource {
        fn from(value: MenuSourceRequest) -> Self {
            match value {
                MenuSourceRequest::BuiltIn => Self::BuiltIn,
                MenuSourceRequest::Custom => Self::Custom,
                MenuSourceRequest::CapabilityPack => Self::CapabilityPack,
            }
        }
    }

    impl From<DomainMainAgentPromptModeRequest> for DomainMainAgentPromptMode {
        fn from(value: DomainMainAgentPromptModeRequest) -> Self {
            match value {
                DomainMainAgentPromptModeRequest::Inherit => Self::Inherit,
                DomainMainAgentPromptModeRequest::Append => Self::Append,
                DomainMainAgentPromptModeRequest::Override => Self::Override,
            }
        }
    }

    impl From<MenuChildDisplayRequest> for NavigationMenuChildDisplay {
        fn from(value: MenuChildDisplayRequest) -> Self {
            match value {
                MenuChildDisplayRequest::Inline => Self::Inline,
                MenuChildDisplayRequest::Flyout => Self::Flyout,
            }
        }
    }
}

use request::*;
