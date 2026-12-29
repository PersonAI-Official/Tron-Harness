use std::{error::Error, fmt};

use crate::shared::id::SnowflakeId;

pub const ADVANCED_DOMAIN_CODE: &str = "ADVANCED";
pub const ZH_CN: &str = "zh-CN";
pub const EN_US: &str = "en-US";
pub const MAX_DOMAIN_MAIN_AGENT_PROMPT_BYTES: usize = 65_536;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DomainMainAgentPromptMode {
    #[default]
    Inherit,
    Append,
    Override,
}

impl DomainMainAgentPromptMode {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::Inherit => "Inherit",
            Self::Append => "Append",
            Self::Override => "Override",
        }
    }

    pub fn from_storage(value: &str) -> Result<Self, NavigationError> {
        match value {
            "Inherit" => Ok(Self::Inherit),
            "Append" => Ok(Self::Append),
            "Override" => Ok(Self::Override),
            _ => Err(NavigationError::InvalidMainAgentPrompt),
        }
    }
}

/// Widget menu codes are stored in the `page_code` column of a `Widget` menu.
pub const WIDGET_CHAT_PROJECTS: &str = "chat.projects";
pub const WIDGET_CHAT_DIRECTORIES: &str = "chat.directories";
pub const WIDGET_CHAT_RECENTS: &str = "chat.recents";
/// Capability-pack widget codes use `<packId>/<surfaceId>` after this prefix.
pub const WIDGET_PACK_PREFIX: &str = "pack:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSource {
    BuiltIn,
    Custom,
    CapabilityPack,
}

impl MenuSource {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::BuiltIn => "BuiltIn",
            Self::Custom => "Custom",
            Self::CapabilityPack => "CapabilityPack",
        }
    }

    pub fn from_storage(value: &str) -> Result<Self, NavigationError> {
        match value {
            "BuiltIn" => Ok(Self::BuiltIn),
            "Custom" => Ok(Self::Custom),
            "CapabilityPack" => Ok(Self::CapabilityPack),
            _ => Err(NavigationError::StorageFailure),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuType {
    Group,
    Internal,
    PackPage,
    ExternalLink,
    /// Rendered by a dedicated shell panel component; `page_code` holds the widget code.
    Widget,
}

impl MenuType {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::Group => "Group",
            Self::Internal => "Internal",
            Self::PackPage => "PackPage",
            Self::ExternalLink => "ExternalLink",
            Self::Widget => "Widget",
        }
    }

    pub fn from_storage(value: &str) -> Result<Self, NavigationError> {
        match value {
            "Group" => Ok(Self::Group),
            "Internal" => Ok(Self::Internal),
            "PackPage" => Ok(Self::PackPage),
            "ExternalLink" => Ok(Self::ExternalLink),
            "Widget" => Ok(Self::Widget),
            _ => Err(NavigationError::StorageFailure),
        }
    }
}

/// Controls how a group item reveals its children in a menu tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationMenuChildDisplay {
    Inline,
    Flyout,
}

impl NavigationMenuChildDisplay {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::Inline => "Inline",
            Self::Flyout => "Flyout",
        }
    }

    pub fn from_storage(value: &str) -> Result<Self, NavigationError> {
        match value {
            "Inline" => Ok(Self::Inline),
            "Flyout" => Ok(Self::Flyout),
            _ => Err(NavigationError::StorageFailure),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedText {
    pub zh_cn: String,
    pub en_us: String,
}

impl LocalizedText {
    pub fn value(&self, locale: &str) -> &str {
        if locale.eq_ignore_ascii_case(EN_US) || locale.to_ascii_lowercase().starts_with("en-") {
            &self.en_us
        } else {
            &self.zh_cn
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationDomain {
    pub id: SnowflakeId,
    pub domain_code: String,
    pub provider_pack_id: Option<String>,
    pub name: LocalizedText,
    pub description: LocalizedText,
    pub built_in: bool,
    pub enabled: bool,
    pub is_default: bool,
    pub position: i64,
    pub main_agent_prompt_mode: DomainMainAgentPromptMode,
    pub main_agent_prompt: String,
    pub pack_default_main_agent_prompt_mode: Option<DomainMainAgentPromptMode>,
    pub pack_default_main_agent_prompt: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationMenuTreeKind {
    Domain,
}

impl NavigationMenuTreeKind {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::Domain => "Domain",
        }
    }

    pub fn from_storage(value: &str) -> Result<Self, NavigationError> {
        match value {
            "Domain" => Ok(Self::Domain),
            _ => Err(NavigationError::StorageFailure),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationMenuTree {
    pub id: SnowflakeId,
    pub tree_code: String,
    pub tree_kind: NavigationMenuTreeKind,
    pub name: LocalizedText,
    pub description: LocalizedText,
    pub built_in: bool,
    pub enabled: bool,
    pub pinned_top_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationMenu {
    pub id: SnowflakeId,
    pub menu_code: String,
    pub source: MenuSource,
    pub menu_type: MenuType,
    pub translations: LocalizedText,
    pub description: LocalizedText,
    pub page_code: Option<String>,
    pub url: Option<String>,
    pub icon: Option<String>,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationTreeItem {
    pub id: SnowflakeId,
    pub menu: NavigationMenu,
    pub parent_menu_code: Option<String>,
    pub position: i64,
    pub child_display: NavigationMenuChildDisplay,
    pub children: Vec<Self>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuQuery {
    pub current: i64,
    pub size: i64,
    pub keyword: String,
    pub source: Option<MenuSource>,
    pub menu_type: Option<MenuType>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationPage<T> {
    pub current: i64,
    pub size: i64,
    pub total: i64,
    pub records: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationError {
    DomainNotFound,
    MenuNotFound,
    ItemNotFound,
    DuplicateDomainCode,
    DuplicateMenuCode,
    DuplicateDefaultDomain,
    DuplicateDomainItem,
    DuplicateDomainItems(Vec<String>),
    InvalidDomainCode,
    InvalidMenuCode,
    InvalidName,
    InvalidTranslation,
    InvalidMenuTarget,
    InvalidExternalUrl,
    InvalidMainAgentPrompt,
    InvalidParent,
    InvalidHierarchy,
    MaxDepthExceeded { depth: usize, max_depth: usize },
    NonLeafItem,
    CapabilityOwned,
    BuiltInMenuProtected,
    BuiltInDomainProtected,
    MenuInUse,
    DomainNotEmpty,
    DomainAccessDenied,
    ManagementAccessDenied,
    StorageFailure,
}

impl fmt::Display for NavigationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::DuplicateDomainItems(codes) = self {
            return write!(
                formatter,
                "menus already exist in this domain: {}",
                codes.join(", ")
            );
        }
        formatter.write_str(match self {
            Self::DomainNotFound => "navigation domain was not found",
            Self::MenuNotFound => "navigation menu was not found",
            Self::ItemNotFound => "navigation menu item was not found",
            Self::DuplicateDomainCode => "navigation domain code already exists",
            Self::DuplicateMenuCode => "navigation menu code already exists",
            Self::DuplicateDefaultDomain => "only one navigation domain can be default",
            Self::DuplicateDomainItem => "menu already exists in this domain",
            Self::DuplicateDomainItems(_) => "menus already exist in this domain",
            Self::InvalidDomainCode => "navigation domain code is invalid",
            Self::InvalidMenuCode => "navigation menu code is invalid",
            Self::InvalidName => "navigation name is required",
            Self::InvalidTranslation => "zh-CN and en-US translations are required",
            Self::InvalidMenuTarget => "menu target does not match its type",
            Self::InvalidExternalUrl => "external menu URL must use http or https",
            Self::InvalidMainAgentPrompt => "domain main agent prompt is invalid",
            Self::InvalidParent => "navigation parent is invalid",
            Self::InvalidHierarchy => "navigation hierarchy operation is invalid",
            Self::MaxDepthExceeded { .. } => "navigation menu depth exceeds the configured maximum",
            Self::NonLeafItem => "navigation menu item must be a leaf",
            Self::CapabilityOwned => "navigation resource is managed by a capability pack",
            Self::BuiltInMenuProtected => "built-in navigation menu is protected",
            Self::BuiltInDomainProtected => "built-in navigation domain is protected",
            Self::MenuInUse => "navigation menu is still used by a domain",
            Self::DomainNotEmpty => "navigation domain must be empty before deletion",
            Self::DomainAccessDenied => "navigation domain is not accessible",
            Self::ManagementAccessDenied => "navigation management permission is required",
            Self::StorageFailure => "navigation storage operation failed",
        })
    }
}

impl Error for NavigationError {}

pub fn validate_domain_code(value: &str) -> Result<String, NavigationError> {
    validate_code(value, NavigationError::InvalidDomainCode)
}

pub fn validate_menu_code(value: &str) -> Result<String, NavigationError> {
    validate_code(value, NavigationError::InvalidMenuCode)
}

fn validate_code(value: &str, error: NavigationError) -> Result<String, NavigationError> {
    let value = value.trim().to_ascii_uppercase();
    if value.is_empty()
        || value.len() > 64
        || !value
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
    {
        return Err(error);
    }
    Ok(value)
}

pub fn validate_translations(text: &LocalizedText) -> Result<(), NavigationError> {
    if text.zh_cn.trim().is_empty() || text.en_us.trim().is_empty() {
        return Err(NavigationError::InvalidTranslation);
    }
    Ok(())
}

pub fn validate_main_agent_prompt(
    mode: DomainMainAgentPromptMode,
    prompt: &str,
) -> Result<String, NavigationError> {
    let trimmed = prompt.trim();
    if trimmed.len() > MAX_DOMAIN_MAIN_AGENT_PROMPT_BYTES {
        return Err(NavigationError::InvalidMainAgentPrompt);
    }
    match mode {
        DomainMainAgentPromptMode::Inherit => Ok(String::new()),
        DomainMainAgentPromptMode::Append | DomainMainAgentPromptMode::Override => {
            if trimmed.is_empty() {
                return Err(NavigationError::InvalidMainAgentPrompt);
            }
            Ok(trimmed.to_owned())
        }
    }
}

pub fn validate_menu_target(
    menu_type: MenuType,
    page_code: Option<&str>,
    url: Option<&str>,
) -> Result<(), NavigationError> {
    match menu_type {
        MenuType::Group if page_code.is_none() && url.is_none() => Ok(()),
        MenuType::Internal | MenuType::PackPage
            if page_code.is_some_and(|value| !value.trim().is_empty()) && url.is_none() =>
        {
            Ok(())
        }
        MenuType::ExternalLink if page_code.is_none() && url.is_some_and(is_http_url) => Ok(()),
        MenuType::ExternalLink => Err(NavigationError::InvalidExternalUrl),
        MenuType::Widget
            if page_code.is_some_and(|value| {
                matches!(value, WIDGET_CHAT_PROJECTS | WIDGET_CHAT_DIRECTORIES | WIDGET_CHAT_RECENTS)
                    || parse_pack_widget_code(value).is_some()
            }) && url.is_none() =>
        {
            Ok(())
        }
        _ => Err(NavigationError::InvalidMenuTarget),
    }
}

/// Parse a capability-pack widget code: `pack:<packId>/<surfaceId>`.
pub fn parse_pack_widget_code(value: &str) -> Option<(&str, &str)> {
    let rest = value.strip_prefix(WIDGET_PACK_PREFIX)?.trim();
    if rest.is_empty()
        || rest
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return None;
    }
    let (pack_id, surface_id) = rest.split_once('/')?;
    if pack_id.is_empty()
        || surface_id.is_empty()
        || surface_id.contains('/')
        || !valid_pack_widget_pack_id(pack_id)
        || !valid_widget_surface_id(surface_id)
    {
        return None;
    }
    Some((pack_id, surface_id))
}

fn valid_pack_widget_pack_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn valid_widget_surface_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
}

fn is_http_url(value: &str) -> bool {
    value.starts_with("http://") || value.starts_with("https://")
}
