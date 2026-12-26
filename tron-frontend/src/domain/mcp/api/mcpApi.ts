import { requestApi } from "@/shared/api/httpClient";

import type {
  ListPlatformMcpServersQuery,
  McpAuthReadiness,
  McpAuthReadinessStatus,
  McpAuthPayload,
  McpAuthKind,
  McpDiscoveredSkillPreview,
  McpElicitationMode,
  McpHealthStatus,
  McpOAuthAuthorizeSession,
  McpOAuthDisconnectResult,
  McpOAuthStatus,
  McpServerTransportKind,
  PlatformMcpGatewayConfig,
  PlatformMcpGatewayPayload,
  PlatformMcpServerDefinitionPayload,
  PlatformMcpServerPayload,
  PlatformMcpServerRecord,
  VerifyPlatformMcpServerDraftPayload,
  VerifyPlatformMcpServerPayload,
  WorkspaceMcpServerRecord,
} from "@/domain/mcp/model";

export const mcpApiEndpoints = {
  getPlatformGateway: "GET /api/v1/mcp/gateway",
  updatePlatformGateway: "PATCH /api/v1/mcp/gateway",
  listPlatformServers: "GET /api/v1/mcp/servers",
  getPlatformServer: "GET /api/v1/mcp/servers/{serverCode}",
  createPlatformServer: "POST /api/v1/mcp/servers",
  verifyPlatformServerDraft: "POST /api/v1/mcp/servers/verify",
  updatePlatformServer: "PATCH /api/v1/mcp/servers/{serverCode}",
  verifyPlatformServer: "POST /api/v1/mcp/servers/{serverCode}/verify",
  enablePlatformServer: "POST /api/v1/mcp/servers/{serverCode}/enable",
  disablePlatformServer: "POST /api/v1/mcp/servers/{serverCode}/disable",
  healthPlatformServer: "POST /api/v1/mcp/servers/{serverCode}/health",
  deletePlatformServer: "DELETE /api/v1/mcp/servers/{serverCode}",
  startPlatformMcpOAuth:
    "POST /api/v1/mcp/servers/{serverCode}/oauth/authorize",
  getPlatformMcpOAuthStatus:
    "GET /api/v1/mcp/servers/{serverCode}/oauth/status",
  disconnectPlatformMcpOAuth:
    "POST /api/v1/mcp/servers/{serverCode}/oauth/disconnect",
  listWorkspaceServers: "GET /api/v1/mcp/workspaces/{workspaceCode}/servers",
  enableWorkspaceServer:
    "POST /api/v1/mcp/workspaces/{workspaceCode}/servers/{serverCode}/enable",
  disableWorkspaceServer:
    "POST /api/v1/mcp/workspaces/{workspaceCode}/servers/{serverCode}/disable",
} as const;

interface PlatformMcpGatewayApi {
  gatewayEnabled: boolean;
  variablesEndpointEnabled: boolean;
  createdAt: string;
  updatedAt: string;
}

interface PlatformMcpServerRecordApi {
  providerPackId?: string | null;
  assignable?: boolean;
  disabledReason?: string | null;
  serverCode: string;
  name: string;
  description?: string | null;
  transportKind?: McpServerTransportKind | Uppercase<McpServerTransportKind>;
  url: string;
  authKind: McpAuthKind | Uppercase<McpAuthKind>;
  authPayload?: McpAuthPayload | Record<string, string> | null;
  headers?: Record<string, string> | null;
  headersVariableRefs?: Record<string, string> | null;
  command?: string | null;
  args?: string[] | null;
  envVariableRefs?: Record<string, string> | null;
  envPassthroughRefs?: string[] | null;
  workingDirectory?: string | null;
  fallbackUrl?: string | null;
  elicitationMode?: McpElicitationMode | Uppercase<McpElicitationMode> | string | null;
  skillsEnabled?: boolean | null;
  mcpProtocolVersion?: string | null;
  discoveredSkillsPreview?: unknown;
  oauthStatus?: Partial<McpOAuthStatus> | null;
  oauthAuthorized?: boolean | null;
  /** Contract A readiness; optional for older backends. */
  authReadiness?: {
    status?: string | null;
    ready?: boolean | null;
    message?: string | null;
    accountKind?: string | null;
    providerId?: string | null;
    providerName?: string | null;
    missingScopes?: unknown;
    actionHref?: string | null;
  } | null;
  enabled: boolean;
  lastHealthStatus?: McpHealthStatus | Lowercase<McpHealthStatus> | null;
  lastHealthMessage?: string | null;
  lastHealthCheckedAt?: string | null;
  createdAt: string;
  updatedAt: string;
}

interface WorkspaceMcpServerRecordApi {
  providerPackId?: string | null;
  assignable?: boolean;
  disabledReason?: string | null;
  serverCode: string;
  name: string;
  description?: string | null;
  enabled: boolean;
  platformEnabled: boolean;
  effectiveEnabled: boolean;
  source?: "platform" | "PLATFORM";
  workspaceOverrideDisabled: boolean;
  lastHealthStatus?: McpHealthStatus | Lowercase<McpHealthStatus> | null;
  lastHealthMessage?: string | null;
  lastHealthCheckedAt?: string | null;
  updatedAt: string;
}

interface PlatformMcpDeleteResultApi {
  serverCode: string;
  deleted: boolean;
}

function normalizeHealthStatus(
  status: PlatformMcpServerRecordApi["lastHealthStatus"]
): McpHealthStatus {
  switch (status) {
    case "healthy":
    case "HEALTHY":
      return "HEALTHY";
    case "unhealthy":
    case "UNHEALTHY":
      return "UNHEALTHY";
    default:
      return "NEVER_CHECKED";
  }
}

function normalizeAuthKind(
  kind: PlatformMcpServerRecordApi["authKind"]
): McpAuthKind {
  switch (kind) {
    case "BEARER_STATIC":
    case "bearer_static":
      return "bearer_static";
    case "EXTERNAL_ACCOUNT":
    case "external_account":
      return "external_account";
    case "MCP_OAUTH":
    case "mcp_oauth":
      return "mcp_oauth";
    default:
      return "none";
  }
}

function normalizeScopes(value: unknown): string[] {
  const entries = Array.isArray(value)
    ? value
    : typeof value === "string"
    ? value.split(/[\s,]+/)
    : [];
  return entries
    .filter((entry): entry is string => typeof entry === "string")
    .map((entry) => entry.trim())
    .filter((entry, index, values) => entry.length > 0 && values.indexOf(entry) === index);
}

function normalizeAuthPayload(value: unknown): McpAuthPayload | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  const record = value as Record<string, unknown>;
  const payload: McpAuthPayload = {};
  for (const [key, entry] of Object.entries(record)) {
    // Server-managed OAuth discovery state stays on the backend; caller-owned
    // extras (e.g. preconfigured OAuth client fields) round-trip untouched.
    if (key === "oauth" || entry === undefined || entry === null) continue;
    if (!(key in payload)) {
      payload[key] = entry;
    }
  }
  if (typeof record.tokenRef === "string") {
    payload.tokenRef = record.tokenRef;
  } else {
    delete payload.tokenRef;
  }
  if (typeof record.accountKind === "string") {
    payload.accountKind = record.accountKind;
  } else {
    delete payload.accountKind;
  }
  const scopes = normalizeScopes(record.scopes);
  if (scopes.length > 0) {
    payload.scopes = scopes;
  } else {
    delete payload.scopes;
  }
  return Object.keys(payload).length > 0 ? payload : null;
}

function normalizeElicitationMode(value: unknown): McpElicitationMode {
  switch (String(value ?? "").toLowerCase()) {
    case "disabled":
      return "disabled";
    case "fallback_on_headless":
      return "fallback_on_headless";
    default:
      return "auto";
  }
}

function normalizeDiscoveredSkillsPreview(
  value: unknown
): McpDiscoveredSkillPreview[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value.flatMap((entry) => {
    if (typeof entry === "string") {
      const name = entry.trim();
      return name
        ? [{ name, description: null, uri: null, sha256: null, namespace: null }]
        : [];
    }
    if (!entry || typeof entry !== "object") {
      return [];
    }
    const record = entry as Record<string, unknown>;
    const uri = typeof record.uri === "string" ? record.uri : null;
    const fallbackName = uri?.split("/").filter(Boolean).pop() ?? "";
    const name = [record.name, record.skillName, record.id]
      .find((item): item is string => typeof item === "string" && item.trim().length > 0)
      ?.trim() ?? fallbackName;
    if (!name) {
      return [];
    }
    return [{
      name,
      description:
        typeof record.description === "string" ? record.description : null,
      uri,
      sha256:
        typeof record.sha256 === "string"
          ? record.sha256
          : typeof record.digest === "string"
          ? record.digest
          : null,
      namespace: typeof record.namespace === "string" ? record.namespace : null,
    }];
  });
}

function normalizeOAuthStatus(value: unknown): McpOAuthStatus | null {
  if (!value || typeof value !== "object") {
    return null;
  }
  const record = value as Record<string, unknown>;
  const status = record.status;
  return {
    providerId: typeof record.providerId === "string" ? record.providerId : "",
    accountKind: typeof record.accountKind === "string" ? record.accountKind : "",
    authorized: record.authorized === true,
    accountCode: typeof record.accountCode === "string" ? record.accountCode : null,
    status:
      status === "connected" || status === "auth_required" || status === "revoked"
        ? status
        : null,
    grantedScopes: normalizeScopes(record.grantedScopes),
    lastError: typeof record.lastError === "string" ? record.lastError : null,
  };
}

const MCP_AUTH_READINESS_STATUSES: readonly McpAuthReadinessStatus[] = [
  "ready",
  "oauth_client_required",
  "account_not_connected",
  "missing_scopes",
  "reauth_required",
  "credentials_missing",
];

function normalizeAuthReadiness(value: unknown): McpAuthReadiness | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  const record = value as Record<string, unknown>;
  const status = MCP_AUTH_READINESS_STATUSES.find((entry) => entry === record.status);
  if (!status) {
    return null;
  }
  return {
    status,
    ready: record.ready === true,
    message: typeof record.message === "string" ? record.message : null,
    accountKind: typeof record.accountKind === "string" ? record.accountKind : null,
    providerId: typeof record.providerId === "string" ? record.providerId : null,
    providerName: typeof record.providerName === "string" ? record.providerName : null,
    missingScopes: normalizeScopes(record.missingScopes),
    actionHref: typeof record.actionHref === "string" ? record.actionHref : null,
  };
}

function normalizeTransportKind(
  kind: PlatformMcpServerRecordApi["transportKind"]
): McpServerTransportKind {
  switch (kind) {
    case "stdio":
    case "STDIO":
      return "stdio";
    default:
      return "streamable_http";
  }
}

function normalizeRecordMap(value: Record<string, string> | null | undefined) {
  if (!value) {
    return {};
  }

  return Object.fromEntries(
    Object.entries(value).filter(([key]) => key.trim().length > 0)
  );
}

function normalizeRecordList(value: string[] | null | undefined) {
  if (!value) {
    return [];
  }

  return value.map((item) => item.trim()).filter((item) => item.length > 0);
}

function normalizePlatformGateway(
  record: PlatformMcpGatewayApi
): PlatformMcpGatewayConfig {
  return {
    gatewayEnabled: record.gatewayEnabled,
    variablesEndpointEnabled: record.variablesEndpointEnabled,
    createdAt: record.createdAt,
    updatedAt: record.updatedAt,
  };
}

function normalizePlatformServer(
  record: PlatformMcpServerRecordApi
): PlatformMcpServerRecord {
  return {
    providerPackId: record.providerPackId,
    assignable: record.assignable,
    disabledReason: record.disabledReason,
    serverCode: record.serverCode,
    name: record.name,
    description: record.description?.trim() ?? "",
    transportKind: normalizeTransportKind(record.transportKind),
    url: record.url,
    authKind: normalizeAuthKind(record.authKind),
    authPayload: normalizeAuthPayload(record.authPayload),
    headers: normalizeRecordMap(record.headers),
    headersVariableRefs: normalizeRecordMap(record.headersVariableRefs),
    command: record.command?.trim() ?? "",
    args: normalizeRecordList(record.args),
    envVariableRefs: normalizeRecordMap(record.envVariableRefs),
    envPassthroughRefs: normalizeRecordList(record.envPassthroughRefs),
    workingDirectory: record.workingDirectory?.trim()
      ? record.workingDirectory.trim()
      : null,
    fallbackUrl: record.fallbackUrl?.trim() ? record.fallbackUrl.trim() : null,
    elicitationMode: normalizeElicitationMode(record.elicitationMode),
    skillsEnabled: record.skillsEnabled !== false,
    mcpProtocolVersion: record.mcpProtocolVersion?.trim()
      ? record.mcpProtocolVersion.trim()
      : null,
    discoveredSkillsPreview: normalizeDiscoveredSkillsPreview(
      record.discoveredSkillsPreview
    ),
    oauthStatus: normalizeOAuthStatus(record.oauthStatus),
    oauthAuthorized:
      record.oauthAuthorized === true ||
      normalizeOAuthStatus(record.oauthStatus)?.authorized === true,
    authReadiness: normalizeAuthReadiness(record.authReadiness),
    enabled: record.enabled,
    lastHealthStatus: normalizeHealthStatus(record.lastHealthStatus),
    lastHealthMessage: record.lastHealthMessage ?? null,
    lastHealthCheckedAt: record.lastHealthCheckedAt ?? null,
    createdAt: record.createdAt,
    updatedAt: record.updatedAt,
  };
}

function normalizeWorkspaceServer(
  record: WorkspaceMcpServerRecordApi
): WorkspaceMcpServerRecord {
  return {
    providerPackId: record.providerPackId,
    assignable: record.assignable,
    disabledReason: record.disabledReason,
    serverCode: record.serverCode,
    name: record.name,
    description: record.description?.trim() ?? "",
    enabled: record.enabled,
    platformEnabled: record.platformEnabled,
    effectiveEnabled: record.effectiveEnabled,
    source: "platform",
    workspaceOverrideDisabled: record.workspaceOverrideDisabled,
    lastHealthStatus: normalizeHealthStatus(record.lastHealthStatus),
    lastHealthMessage: record.lastHealthMessage ?? null,
    lastHealthCheckedAt: record.lastHealthCheckedAt ?? null,
    updatedAt: record.updatedAt,
  };
}

function normalizePayload(
  payload: PlatformMcpServerDefinitionPayload | PlatformMcpServerPayload
) {
  return {
    ...payload,
    description: payload.description.trim(),
    url: payload.url.trim(),
    authPayload: normalizeAuthPayload(payload.authPayload),
    headers: normalizeRecordMap(payload.headers),
    headersVariableRefs: normalizeRecordMap(payload.headersVariableRefs),
    command: payload.command.trim(),
    args: normalizeRecordList(payload.args),
    envVariableRefs: normalizeRecordMap(payload.envVariableRefs),
    envPassthroughRefs: normalizeRecordList(payload.envPassthroughRefs),
    workingDirectory: payload.workingDirectory.trim(),
    fallbackUrl: payload.fallbackUrl?.trim() ? payload.fallbackUrl.trim() : null,
    elicitationMode: normalizeElicitationMode(payload.elicitationMode),
    skillsEnabled: payload.skillsEnabled !== false,
  };
}

export function fetchPlatformMcpGateway(signal?: AbortSignal) {
  return requestApi<PlatformMcpGatewayApi>(mcpApiEndpoints.getPlatformGateway, {
    signal,
  }).then(normalizePlatformGateway);
}

export function updatePlatformMcpGateway(payload: PlatformMcpGatewayPayload) {
  return requestApi<PlatformMcpGatewayApi>(
    mcpApiEndpoints.updatePlatformGateway,
    {
      body: payload,
    }
  ).then(normalizePlatformGateway);
}

export function fetchPlatformMcpServers(
  query: ListPlatformMcpServersQuery = {},
  signal?: AbortSignal
) {
  return requestApi<PlatformMcpServerRecordApi[]>(
    mcpApiEndpoints.listPlatformServers,
    {
      queryParams: {
        search: query.search,
        status: query.status,
      },
      signal,
    }
  ).then((records) => records.map(normalizePlatformServer));
}

export function fetchPlatformMcpServer(
  serverCode: string,
  signal?: AbortSignal
) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.getPlatformServer,
    {
      pathParams: { serverCode },
      signal,
    }
  ).then(normalizePlatformServer);
}

export function createPlatformMcpServer(payload: PlatformMcpServerPayload) {
  const requestPayload = normalizePayload(payload);
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.createPlatformServer,
    {
      body: requestPayload,
    }
  ).then(normalizePlatformServer);
}

export function verifyPlatformMcpServerDraft(
  payload: VerifyPlatformMcpServerDraftPayload
) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.verifyPlatformServerDraft,
    {
      body: {
        workspaceCode: payload.workspaceCode,
        definition: normalizePayload(payload.definition),
      },
    }
  ).then(normalizePlatformServer);
}

export function updatePlatformMcpServer(
  serverCode: string,
  payload: PlatformMcpServerDefinitionPayload
) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.updatePlatformServer,
    {
      pathParams: { serverCode },
      body: normalizePayload(payload),
    }
  ).then(normalizePlatformServer);
}

export function verifyPlatformMcpServer(
  serverCode: string,
  payload?: VerifyPlatformMcpServerPayload
) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.verifyPlatformServer,
    {
      pathParams: { serverCode },
      body: payload?.definition
        ? {
            workspaceCode: payload.workspaceCode,
            definition: normalizePayload(payload.definition),
          }
        : {
            workspaceCode: payload?.workspaceCode,
          },
    }
  ).then(normalizePlatformServer);
}

export function enablePlatformMcpServer(serverCode: string) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.enablePlatformServer,
    {
      pathParams: { serverCode },
    }
  ).then(normalizePlatformServer);
}

export function disablePlatformMcpServer(serverCode: string) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.disablePlatformServer,
    {
      pathParams: { serverCode },
    }
  ).then(normalizePlatformServer);
}

export function healthCheckPlatformMcpServer(serverCode: string) {
  return requestApi<PlatformMcpServerRecordApi>(
    mcpApiEndpoints.healthPlatformServer,
    {
      pathParams: { serverCode },
    }
  ).then(normalizePlatformServer);
}

export function deletePlatformMcpServer(serverCode: string) {
  return requestApi<PlatformMcpDeleteResultApi>(
    mcpApiEndpoints.deletePlatformServer,
    {
      pathParams: { serverCode },
    }
  );
}

export function startPlatformMcpOAuth(serverCode: string, scopes?: string[]) {
  return requestApi<McpOAuthAuthorizeSession>(
    mcpApiEndpoints.startPlatformMcpOAuth,
    {
      pathParams: { serverCode },
      body: scopes && scopes.length > 0 ? { scopes } : {},
    }
  ).then((session) => ({
    providerId: session.providerId ?? "",
    accountKind: session.accountKind ?? "",
    sessionId: session.sessionId ?? "",
    authorizeUrl: session.authorizeUrl ?? "",
    expiresAt: (() => {
      const expiresAt = Number(session.expiresAt) || 0;
      return expiresAt > 0 && expiresAt < 1e11 ? expiresAt * 1000 : expiresAt;
    })(),
  }));
}

export function fetchPlatformMcpOAuthStatus(
  serverCode: string,
  signal?: AbortSignal
) {
  return requestApi<McpOAuthStatus>(
    mcpApiEndpoints.getPlatformMcpOAuthStatus,
    { pathParams: { serverCode }, signal }
  ).then((status) => normalizeOAuthStatus(status) ?? {
    providerId: `mcp:${serverCode}`,
    accountKind: "mcp_oauth",
    authorized: false,
    accountCode: null,
    status: null,
    grantedScopes: [],
    lastError: null,
  });
}

export function disconnectPlatformMcpOAuth(
  serverCode: string,
  options: { force?: boolean } = {}
) {
  return requestApi<McpOAuthDisconnectResult>(
    mcpApiEndpoints.disconnectPlatformMcpOAuth,
    {
      pathParams: { serverCode },
      body: { force: options.force ?? false },
    }
  );
}

export function fetchWorkspaceMcpServers(
  workspaceCode: string,
  search?: string,
  signal?: AbortSignal
) {
  return requestApi<WorkspaceMcpServerRecordApi[]>(
    mcpApiEndpoints.listWorkspaceServers,
    {
      pathParams: { workspaceCode },
      queryParams: { search },
      signal,
    }
  ).then((records) => records.map(normalizeWorkspaceServer));
}

export function enableWorkspaceMcpServer(
  workspaceCode: string,
  serverCode: string
) {
  return requestApi<WorkspaceMcpServerRecordApi>(
    mcpApiEndpoints.enableWorkspaceServer,
    {
      pathParams: { workspaceCode, serverCode },
    }
  ).then(normalizeWorkspaceServer);
}

export function disableWorkspaceMcpServer(
  workspaceCode: string,
  serverCode: string
) {
  return requestApi<WorkspaceMcpServerRecordApi>(
    mcpApiEndpoints.disableWorkspaceServer,
    {
      pathParams: { workspaceCode, serverCode },
    }
  ).then(normalizeWorkspaceServer);
}
