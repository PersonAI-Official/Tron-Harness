use serde::{Deserialize, Serialize};

pub const DEFAULT_CAPABILITY_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/PersonAI-Official/tron-market/main/index.json";
pub const DEFAULT_CAPABILITY_INDEX_TTL_SECONDS: u64 = 600;
pub const MIN_CAPABILITY_INDEX_TTL_SECONDS: u64 = 30;
pub const MAX_CAPABILITY_INDEX_TTL_SECONDS: u64 = 86_400;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CapabilityCenterConfig {
    pub registry_url: String,
    pub mirror_base_url: String,
    pub index_ttl_seconds: u64,
}

impl Default for CapabilityCenterConfig {
    fn default() -> Self {
        Self {
            registry_url: DEFAULT_CAPABILITY_REGISTRY_URL.into(),
            mirror_base_url: String::new(),
            index_ttl_seconds: DEFAULT_CAPABILITY_INDEX_TTL_SECONDS,
        }
    }
}

impl CapabilityCenterConfig {
    pub fn validate(&mut self) -> Result<(), String> {
        self.registry_url = validate_registry_url(&self.registry_url)?;
        self.mirror_base_url = validate_mirror_base_url(&self.mirror_base_url)?;
        if !(MIN_CAPABILITY_INDEX_TTL_SECONDS..=MAX_CAPABILITY_INDEX_TTL_SECONDS)
            .contains(&self.index_ttl_seconds)
        {
            return Err(format!(
                "capabilityCenter.indexTtlSeconds must be between {MIN_CAPABILITY_INDEX_TTL_SECONDS} and {MAX_CAPABILITY_INDEX_TTL_SECONDS}"
            ));
        }
        Ok(())
    }

    pub(super) fn apply_overrides(&mut self, overrides: CapabilityCenterFileConfig) {
        if let Some(value) = overrides.registry_url {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                self.registry_url = trimmed.to_owned();
            }
        }
        if let Some(value) = overrides.mirror_base_url {
            self.mirror_base_url = value.trim().trim_end_matches('/').to_owned();
        }
        if let Some(value) = overrides.index_ttl_seconds {
            self.index_ttl_seconds = value;
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct CapabilityCenterFileConfig {
    registry_url: Option<String>,
    mirror_base_url: Option<String>,
    index_ttl_seconds: Option<u64>,
}

pub fn validate_registry_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("capabilityCenter.registryUrl must not be empty".into());
    }
    let url = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("invalid capabilityCenter.registryUrl: {e}"))?;
    if !is_allowed_scheme(&url)
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "capabilityCenter.registryUrl must use HTTPS (or loopback HTTP) without credentials or fragments"
                .into(),
        );
    }
    if is_forbidden_ip_host(&url) {
        return Err(
            "capabilityCenter.registryUrl cannot target private, link-local, or non-public IP addresses"
                .into(),
        );
    }
    Ok(url.to_string())
}

pub fn validate_mirror_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.contains('\\') {
        return Err("capabilityCenter.mirrorBaseUrl contains invalid characters".into());
    }
    let url = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("invalid capabilityCenter.mirrorBaseUrl: {e}"))?;
    if !is_allowed_scheme(&url)
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "capabilityCenter.mirrorBaseUrl must use HTTPS (or loopback HTTP) without credentials, query parameters, or fragments"
                .into(),
        );
    }
    if is_forbidden_ip_host(&url) {
        return Err(
            "capabilityCenter.mirrorBaseUrl cannot target private, link-local, or non-public IP addresses"
                .into(),
        );
    }
    Ok(url.to_string().trim_end_matches('/').to_owned())
}

pub(crate) fn is_forbidden_ip_host(url: &reqwest::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !ip.is_loopback() && is_non_public_ipv4(ip),
        Some(url::Host::Ipv6(ip)) => {
            if ip.is_loopback() {
                return false;
            }
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return !mapped.is_loopback() && is_non_public_ipv4(mapped);
            }
            ip.is_unspecified()
                || ip.is_multicast()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
                || (ip.segments()[0] == 0x2001 && ip.segments()[1] == 0x0db8)
        }
        Some(url::Host::Domain(_)) => false,
        None => true,
    }
}

fn is_non_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || (a == 100 && (64..=127).contains(&b))
        || a == 0
}

fn is_allowed_scheme(url: &reqwest::Url) -> bool {
    if url.scheme() == "https" {
        return true;
    }
    if url.scheme() != "http" {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}
