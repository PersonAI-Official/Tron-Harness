export type McpHealthStatus = "HEALTHY" | "UNHEALTHY" | "NEVER_CHECKED";
export type McpAuthKind =
  | "none"
  | "bearer_static"
  | "external_account"
  | "mcp_oauth";
export type McpServerTransportKind = "streamable_http" | "stdio";
export type McpElicitationMode = "auto" | "disabled" | "fallback_on_headless";
export type McpAccessMode =
  | "disabled"
  | "all_enabled_servers"
  | "selected_servers";

/** `authPayload` is a small per-kind JSON object, not a flat string map. */
export interface McpAuthPayload {
  tokenRef?: string;
  accountKind?: string;
  scopes?: string[];
  [key: string]: unknown;
}

/** Read-only catalog entry discovered through `io.modelcontextprotocol/skills`. */
export interface McpDiscoveredSkillPreview {
  name: string;
  description: string | null;
  uri: string | null;
  sha256: string | null;
  namespace: string | null;
}

/** OAuth 2.1 discovery/authorization state for one MCP server. */
export interface McpOAuthStatus {
  providerId: string;
  accountKind: string;
  authorized: boolean;
  accountCode: string | null;
  status: "connected" | "auth_required" | "revoked" | null;
  grantedScopes: string[];
  lastError: string | null;
}

export interface McpOAuthAuthorizeSession {
  providerId: string;
  accountKind: string;
  sessionId: string;
  authorizeUrl: string;
  expiresAt: number;
}

export interface McpOAuthDisconnectResult {
  providerId: string;
  disconnected: boolean;
}

/**
 * Local authorization readiness reported by the MCP layer (Contract A).
 * It is independent from the remote health probe: an unready server must not
 * be shown as an unhealthy connection.
 */
export type McpAuthReadinessStatus =
  | "ready"
  | "oauth_client_required"
  | "account_not_connected"
  | "missing_scopes"
  | "reauth_required"
  | "credentials_missing";

/** Read-only readiness snapshot returned on platform MCP server records. */
export interface McpAuthReadiness {
  status: McpAuthReadinessStatus;
  ready: boolean;
  message?: string | null;
  accountKind?: string | null;
  providerId?: string | null;
  providerName?: string | null;
  missingScopes?: string[];
  actionHref?: string | null;
}

export interface PlatformMcpGatewayConfig {
  gatewayEnabled: boolean;
  variablesEndpointEnabled: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface PlatformMcpServerRecord {
  providerPackId?: string | null;
  assignable?: boolean;
  disabledReason?: string | null;
  serverCode: string;
  name: string;
  description: string;
  transportKind: McpServerTransportKind;
  url: string;
  authKind: McpAuthKind;
  authPayload: McpAuthPayload | null;
  headers: Record<string, string>;
  headersVariableRefs: Record<string, string>;
  command: string;
  args: string[];
  envVariableRefs: Record<string, string>;
  envPassthroughRefs: string[];
  workingDirectory: string | null;
  fallbackUrl: string | null;
  elicitationMode: McpElicitationMode;
  skillsEnabled: boolean;
  mcpProtocolVersion: string | null;
  discoveredSkillsPreview: McpDiscoveredSkillPreview[];
  oauthStatus: McpOAuthStatus | null;
  oauthAuthorized: boolean;
  authReadiness?: McpAuthReadiness | null;
  enabled: boolean;
  lastHealthStatus: McpHealthStatus;
  lastHealthMessage: string | null;
  lastHealthCheckedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface WorkspaceMcpServerRecord {
  providerPackId?: string | null;
  assignable?: boolean;
  disabledReason?: string | null;
  serverCode: string;
  name: string;
  description: string;
  enabled: boolean;
  platformEnabled: boolean;
  effectiveEnabled: boolean;
  source: "platform";
  workspaceOverrideDisabled: boolean;
  lastHealthStatus: McpHealthStatus;
  lastHealthMessage: string | null;
  lastHealthCheckedAt: string | null;
  updatedAt: string;
}

export interface PlatformMcpGatewayPayload {
  gatewayEnabled: boolean;
  variablesEndpointEnabled: boolean;
}

export interface PlatformMcpServerDefinitionPayload {
  name: string;
  description: string;
  transportKind: McpServerTransportKind;
  url: string;
  authKind: McpAuthKind;
  authPayload: McpAuthPayload | null;
  headers: Record<string, string>;
  headersVariableRefs: Record<string, string>;
  command: string;
  args: string[];
  envVariableRefs: Record<string, string>;
  envPassthroughRefs: string[];
  workingDirectory: string;
  fallbackUrl: string | null;
  elicitationMode: McpElicitationMode;
  skillsEnabled: boolean;
}

export interface PlatformMcpServerPayload
  extends PlatformMcpServerDefinitionPayload {
  serverCode: string;
}

export interface ListPlatformMcpServersQuery {
  search?: string;
  status?: "enabled" | "disabled" | "healthy" | "unhealthy" | "never_checked";
}

export interface VerifyPlatformMcpServerDraftPayload {
  workspaceCode?: string;
  definition: PlatformMcpServerPayload;
}

export interface VerifyPlatformMcpServerPayload {
  workspaceCode?: string;
  definition?: PlatformMcpServerDefinitionPayload;
}
