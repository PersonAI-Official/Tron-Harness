#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    WorkspaceRequired,
    VerifyContextRequired,
    InvalidWorkspace,
    ServerNotFound,
    DuplicateServerCode,
    InvalidServerCode,
    InvalidServerName,
    InvalidServerUrl,
    InvalidServerDefinition,
    EffectiveEnableDenied,
    GatewayDisabled,
    VerificationFailed(String),
    RuntimeDiscoveryFailed(String),
    TransportUnauthorized,
    /// The external-account/OAuth2 engine plumbing is not available.
    OAuthUnavailable,
    /// The server is not configured for MCP OAuth 2.1 discovery.
    OAuthNotConfigured,
    /// Discovery, client registration or authorization failed.
    OAuthFailed(String),
    /// Explicitly requested MCP OAuth scopes failed validation (RFC 6749 token
    /// syntax, per-token length or scope count) before any discovery.
    OAuthScopeInvalid(String),
    StorageFailure,
}

impl std::fmt::Display for McpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WorkspaceRequired => formatter.write_str("workspace code is required"),
            Self::VerifyContextRequired => {
                formatter.write_str("workspace code is required to resolve variable references")
            }
            Self::InvalidWorkspace => formatter.write_str("invalid workspace"),
            Self::ServerNotFound => formatter.write_str("MCP server not found"),
            Self::DuplicateServerCode => formatter.write_str("duplicate MCP server code"),
            Self::InvalidServerCode => formatter.write_str("invalid MCP server code"),
            Self::InvalidServerName => formatter.write_str("invalid MCP server name"),
            Self::InvalidServerUrl => formatter.write_str("invalid MCP server URL"),
            Self::InvalidServerDefinition => formatter.write_str("invalid MCP server definition"),
            Self::EffectiveEnableDenied => {
                formatter.write_str("platform-disabled server cannot be effectively enabled")
            }
            Self::GatewayDisabled => formatter.write_str("MCP gateway is disabled"),
            Self::VerificationFailed(message) => {
                write!(formatter, "MCP verification failed: {message}")
            }
            Self::RuntimeDiscoveryFailed(message) => {
                write!(formatter, "MCP runtime discovery failed: {message}")
            }
            Self::TransportUnauthorized => {
                formatter.write_str("MCP transport requires bearer auth")
            }
            Self::OAuthUnavailable => {
                formatter.write_str("MCP OAuth is unavailable for this host")
            }
            Self::OAuthNotConfigured => {
                formatter.write_str("MCP server is not configured for OAuth")
            }
            Self::OAuthFailed(message) => write!(formatter, "MCP OAuth failed: {message}"),
            Self::OAuthScopeInvalid(message) => {
                write!(formatter, "invalid MCP OAuth scope request: {message}")
            }
            Self::StorageFailure => formatter.write_str("MCP storage failure"),
        }
    }
}

impl std::error::Error for McpError {}
