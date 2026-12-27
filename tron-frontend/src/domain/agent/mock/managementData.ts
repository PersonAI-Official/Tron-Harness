import type {
  CreateInternalAgentPayload,
  ListToolsQuery,
  McpAccessMode,
  PlatformSystemAgentRecord,
  PlatformSystemAgentRescanResult,
  PlatformToolRecord,
  ToolCatalogDomainRecord,
  ToolAssignmentMode,
  WorkspaceInternalAgentMcpPolicyPayload,
  WorkspaceInternalAgentPolicyPayload,
  WorkspaceInternalAgentRecord,
  WorkspaceSystemAgentRecord,
  SystemAgentProfilePayload,
} from "@/domain/agent/model";
import { PLATFORM_INTERNAL_AGENT_SCOPE } from "@/domain/agent/model";
import { listPlatformMcpServersMock, listEffectiveEnabledWorkspaceMcpServerCodesMock } from "@/domain/mcp/mock";

const scanBaseMs = Date.parse("2026-05-29T09:30:00Z");
let scanSequence = 0;

type SystemAgentSeed = {
  agentCode: string;
  baseAgentCode?: string | null;
  modelId?: string | null;
  fastMode?: boolean;
  reasoningEffort?: SystemAgentProfilePayload["reasoningEffort"];
  avatarId?: string | null;
  available: boolean;
  description: string;
  models: Array<{ modelId: string; displayName: string }>;
  name: string;
  platformEnabled: boolean;
  source: string;
  lastScannedAt: string | null;
};

let systemAgentRegistry: SystemAgentSeed[] = [
  {
    agentCode: "codex",
    available: true,
    description: "OpenAI coding agent runtime used for structured feature delivery.",
    models: [
      { modelId: "gpt-5-codex", displayName: "GPT-5 Codex" },
      { modelId: "gpt-5-codex-low", displayName: "GPT-5 Codex Low" },
    ],
    name: "Codex",
    platformEnabled: true,
    source: "System Scan",
    lastScannedAt: "2026-05-29T09:30:00Z",
  },
  {
    agentCode: "opencode",
    available: true,
    description: "Local CLI coding agent kept as a platform-level fallback executor.",
    models: [
      { modelId: "openai/gpt-4.1", displayName: "OpenAI GPT-4.1" },
    ],
    name: "OpenCode",
    platformEnabled: false,
    source: "System Scan",
    lastScannedAt: "2026-05-29T09:30:00Z",
  },
];

type ToolDomainSeed = {
  domainCode: string;
  name: string;
  description: string;
  sampleTools: string[];
  hasMutationTools: boolean;
};

const toolDomainSeed: ToolDomainSeed[] = [
  {
    domainCode: "workspace",
    description: "Workspace discovery and metadata lookup for platform workspaces.",
    hasMutationTools: false,
    name: "Workspace",
    sampleTools: ["workspace.page", "workspace.get"],
  },
  {
    domainCode: "automation",
    description: "Scheduled automation management and manual execution tools.",
    hasMutationTools: true,
    name: "Automation",
    sampleTools: ["automation.page", "automation.create", "automation.update"],
  },
  {
    domainCode: "agent",
    description: "Introspection and lifecycle actions for registered internal agents and policies.",
    hasMutationTools: true,
    name: "Agent",
    sampleTools: ["agents.get", "agents.workspace.get"],
  },
];

type ToolSeed = {
  toolCode: string;
  toolName?: string;
  domainCode: string;
  name: string;
  description: string;
  operationKind: PlatformToolRecord["operationKind"];
};

const toolSeed: ToolSeed[] = [
  {
    description: "Page readable workspaces and workspace metadata.",
    domainCode: "workspace",
    name: "Page Workspaces",
    operationKind: "query",
    toolCode: "workspace.page",
  },
  {
    description: "Get workspace details and inherited policy summary.",
    domainCode: "workspace",
    name: "Get Workspace",
    operationKind: "query",
    toolCode: "workspace.get",
  },
  {
    description: "Page scheduled automations in a workspace.",
    domainCode: "automation",
    name: "Page Automations",
    operationKind: "query",
    toolCode: "automation.page",
  },
  {
    description: "Get one automation detail.",
    domainCode: "automation",
    name: "Get Automation",
    operationKind: "query",
    toolCode: "automation.get",
  },
  {
    description: "Create a scheduled automation.",
    domainCode: "automation",
    name: "Create Automation",
    operationKind: "command",
    toolCode: "automation.create",
  },
  {
    description: "Update automation metadata, schedule, or status.",
    domainCode: "automation",
    name: "Update Automation",
    operationKind: "command",
    toolCode: "automation.update",
  },
  {
    description: "Archive an automation.",
    domainCode: "automation",
    name: "Delete Automation",
    operationKind: "command",
    toolCode: "automation.delete",
  },
  {
    description: "Restore an archived automation.",
    domainCode: "automation",
    name: "Restore Automation",
    operationKind: "command",
    toolCode: "automation.restore",
  },
  {
    description: "Run an automation immediately.",
    domainCode: "automation",
    name: "Execute Automation",
    operationKind: "command",
    toolCode: "automation.execute",
  },
  {
    description: "Get a single internal or system agent profile.",
    domainCode: "agent",
    name: "Get Agent",
    operationKind: "query",
    toolCode: "agents.get",
  },
  {
    description: "Get per-workspace internal-agent policy and assignment context.",
    domainCode: "agent",
    name: "Get Workspace Agent",
    operationKind: "query",
    toolCode: "agents.workspace.get",
  },
  {
    description: "Patch internal-agent policy mode and exposure behavior.",
    domainCode: "agent",
    name: "Patch Workspace Agent Policy",
    operationKind: "command",
    toolCode: "agents.workspace.patch_policy",
  },
];

type WorkspaceInternalAgentSeed = {
  enabled?: boolean;
  avatarId?: string;
  candidateModelCodes?: string[];
  groupName?: string | null;
  nativeToolSchemeCode?: string | null;
  selectedCategoryCodes?: string[];

  rolePrompt: string;
  agentCode: string;
  description: string;
  maxSteps: number;
  maxToolCalls: number;
  maxParallelToolCalls: number;
  mcpAccessMode: McpAccessMode;
  name: string;
  selectedServerCodes: string[];
  selectedToolCodes: string[];
  toolAssignmentMode: ToolAssignmentMode;
};

const workspaceInternalAgentSeed: WorkspaceInternalAgentSeed[] = [
  {
    rolePrompt: "Understand user goals, advance tasks, coordinate tools and sub-agents, and own the final result.",

    agentCode: "main-agent",
    avatarId: "red-blue-pills",
    description: "Primary workspace internal agent with access to platform business tools.",
    groupName: "主智能体",
    maxSteps: 0,
    maxToolCalls: 0,
    maxParallelToolCalls: 10,
    mcpAccessMode: "all_enabled_servers",
    name: "Main Agent",
    selectedServerCodes: [],
    selectedToolCodes: [],
    toolAssignmentMode: "all_tools",
  },
  ...[
    { agentCode: "explore-agent", name: "Explore Agent", rolePrompt: "Explore projects and materials read-only, and provide accurate, relevant, traceable context.", groupName: "探索", avatarId: "fox" },
  ].map(({ agentCode, name, rolePrompt, groupName, avatarId }) => ({
    agentCode,
    name,
    groupName,
    description: "Built-in agent for read-only exploration.",
    rolePrompt,

    avatarId,
    maxSteps: 0,
    maxToolCalls: 0,
    maxParallelToolCalls: 10,
    mcpAccessMode: "all_enabled_servers" as const,
    selectedServerCodes: [],
    selectedToolCodes: [],
    toolAssignmentMode: agentCode === "explore-agent" ? "all_read_only_tools" as const : "all_tools" as const,
  })),
  {
    rolePrompt: "Query, create, update, and delete Tron platform resources, configuration, and data to accomplish platform management tasks according to user goals.",
    agentCode: "tron-agent",
    avatarId: "tibo",
    description: "Built-in platform agent for CRUD management of Tron platform resources, configuration and data.",
    groupName: "平台",
    maxSteps: 0,
    maxToolCalls: 0,
    maxParallelToolCalls: 10,
    mcpAccessMode: "disabled",
    name: "Tron Agent",
    selectedServerCodes: [],
    selectedToolCodes: [],
    toolAssignmentMode: "all_platform_tools",
  },
];

type InternalAgentOverride = Pick<WorkspaceInternalAgentSeed, "agentCode"> & Partial<WorkspaceInternalAgentSeed>;
let workspaceOverrides: Record<string, InternalAgentOverride[]> = {};
const workspaceInternalAgentDefinitions: Record<string, WorkspaceInternalAgentSeed[]> = {};
let workspaceSystemAgentOverrides: Record<string, string[]> = {};

function nextScanTimestamp() {
  const timestamp = new Date(scanBaseMs + scanSequence * 60_000).toISOString();
  scanSequence += 1;
  return timestamp;
}

function cloneSystemAgentRecord(record: PlatformSystemAgentRecord | WorkspaceSystemAgentRecord) {
  return {
    ...record,
    models: [...record.models],
  };
}

function cloneToolDomainRecord(record: ToolCatalogDomainRecord): ToolCatalogDomainRecord {
  return { ...record, sampleTools: [...record.sampleTools] };
}

function cloneToolRecord(record: PlatformToolRecord): PlatformToolRecord {
  return { ...record };
}

function buildPlatformStatus(record: SystemAgentSeed) {
  if (!record.available) return "Unavailable" as const;
  return record.platformEnabled ? "Enabled" as const : "Disabled" as const;
}

function buildPlatformRecord(record: SystemAgentSeed): PlatformSystemAgentRecord {
  const status = buildPlatformStatus(record);
  return {
    agentCode: record.agentCode,
    baseAgentCode: record.baseAgentCode,
    avatarId: record.avatarId,
    fastMode: record.fastMode ?? false,
    reasoningEffort: record.reasoningEffort,
    modelId: record.modelId,
    available: record.available,
    description: record.description,
    enabled: status === "Enabled",
    lastScannedAt: record.lastScannedAt,
    models: [...record.models],
    name: record.name,
    source: record.source,
    status,
  };
}

function buildWorkspaceSystemRecord(workspaceCode: string, record: SystemAgentSeed): WorkspaceSystemAgentRecord {
  const workspaceAgentOverrides = workspaceSystemAgentOverrides[workspaceCode] ?? [];
  const workspaceOverrideDisabled = workspaceAgentOverrides.includes(record.agentCode);
  const enabled = record.available && record.platformEnabled && !workspaceOverrideDisabled;
  const status = !record.available
    ? "Unavailable"
    : enabled
      ? "Enabled"
      : "Disabled";

  return {
    agentCode: record.agentCode,
    baseAgentCode: record.baseAgentCode,
    avatarId: record.avatarId,
    fastMode: record.fastMode ?? false,
    reasoningEffort: record.reasoningEffort,
    modelId: record.modelId,
    available: record.available,
    description: record.description,
    enabled,
    inheritedFrom: "Platform",
    lastScannedAt: record.lastScannedAt,
    models: [...record.models],
    name: record.name,
    platformEnabled: record.platformEnabled,
    source: record.source,
    status,
    workspaceOverrideDisabled,
  };
}

function cloneWorkspaceSystemRecord(workspaceCode: string, record: SystemAgentSeed): WorkspaceSystemAgentRecord {
  const workspaceRecord = buildWorkspaceSystemRecord(workspaceCode, record);
  return {
    ...workspaceRecord,
    models: [...workspaceRecord.models],
  };
}

function normalizeToolCatalogDomain(record: ToolDomainSeed): ToolCatalogDomainRecord {
  const normalizedTools = toolSeed.filter((tool) => tool.domainCode === record.domainCode);
  const validTools = normalizedTools
    .filter((tool) => tool.operationKind)
    .map((tool) => tool.toolCode);
  const hasMutationTools = normalizedTools.some((tool) => tool.operationKind === "command");

  return {
    domainCode: record.domainCode,
    description: record.description,
    hasMutationTools,
    name: record.name,
    sampleTools: (record.sampleTools.length ? record.sampleTools : validTools).filter((toolCode) => validTools.includes(toolCode)),
    toolCount: normalizedTools.length,
  };
}

function getToolDomains() {
  return toolDomainSeed.map(normalizeToolCatalogDomain);
}

function getTools(): PlatformToolRecord[] {
  return toolSeed.map((tool) => ({
    ...tool,
    category: { code: "tron.platform", names: { "en-US": "Platform", "zh-CN": "平台" } },
    platformBuiltin: true,
    toolName: tool.toolName ?? tool.toolCode.replaceAll(".", "_"),
  }));
}

function getWorkspaceInternalAgentOverrides(workspaceCode: string) {
  if (!workspaceOverrides[workspaceCode]) {
    workspaceOverrides[workspaceCode] = [];
  }
  return workspaceOverrides[workspaceCode];
}

function getWorkspaceInternalAgentOverride(workspaceCode: string, agentCode: string) {
  return getWorkspaceInternalAgentOverrides(workspaceCode).find((item) => item.agentCode === agentCode) ?? null;
}

function upsertWorkspaceInternalAgentOverride(workspaceCode: string, next: InternalAgentOverride) {
  const overrides = getWorkspaceInternalAgentOverrides(workspaceCode)
    .filter((item) => item.agentCode !== next.agentCode);
  workspaceOverrides = {
    ...workspaceOverrides,
    [workspaceCode]: [...overrides, next],
  };
}

function normalizeWorkspaceInternalAgentSelectedTools(toolCodes: string[] = []) {
  const validToolCodeSet = new Set(toolSeed.map((tool) => tool.toolCode));
  return [...new Set(toolCodes)].filter((toolCode) => validToolCodeSet.has(toolCode));
}

function buildWorkspaceInternalAgentRecord(workspaceCode: string, agentCode: string): WorkspaceInternalAgentRecord {
  const platformDefinitions = [...workspaceInternalAgentSeed, ...(workspaceInternalAgentDefinitions[PLATFORM_INTERNAL_AGENT_SCOPE] ?? [])];
  const platformBase = platformDefinitions.find((item) => item.agentCode === agentCode);
  const localBase = (workspaceInternalAgentDefinitions[workspaceCode] ?? []).find((item) => item.agentCode === agentCode);
  const base = platformBase ?? localBase;
  if (!base) throw new Error(`Internal agent ${agentCode} was not found.`);
  const platformOverride = getWorkspaceInternalAgentOverride(PLATFORM_INTERNAL_AGENT_SCOPE, agentCode);
  const override = workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE ? null : getWorkspaceInternalAgentOverride(workspaceCode, agentCode);
  const effective = { ...base, ...platformOverride, ...override };
  const platformDefined = Boolean(platformBase);
  const source = workspaceCode !== PLATFORM_INTERNAL_AGENT_SCOPE && (override || !platformDefined) ? "workspace_override" : "platform_default";
  const effectiveEnabledServerCodeSet = new Set(workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE
    ? listPlatformMcpServersMock().filter((server) => server.enabled).map((server) => server.serverCode)
    : listEffectiveEnabledWorkspaceMcpServerCodesMock(workspaceCode));

  const selectedCategoryCodes = effective.selectedCategoryCodes ?? [];
  // Every seeded tool is a built-in platform tool (category "tron.platform").
  // Like the API, expose the effective assignment list for the active mode.
  const selectedToolCodes = effective.toolAssignmentMode === "selected_tools"
    ? normalizeWorkspaceInternalAgentSelectedTools(effective.selectedToolCodes)
    : toolSeed
      .filter((tool) => {
        if (effective.toolAssignmentMode === "all_tools" || effective.toolAssignmentMode === "all_platform_tools") return true;
        if (effective.toolAssignmentMode === "all_read_only_tools") return tool.operationKind === "query";
        return selectedCategoryCodes.includes("tron.platform")
          || (selectedCategoryCodes.includes("readonly") && tool.operationKind === "query");
      })
      .map((tool) => tool.toolCode);
  const selectedServerCodes = effective.mcpAccessMode === "selected_servers"
    ? [...new Set(effective.selectedServerCodes)].filter((serverCode) => effectiveEnabledServerCodeSet.has(serverCode))
    : [];

  return {
    agentCode: effective.agentCode,
    enabled: effective.enabled !== false,
    description: effective.description,
    rolePrompt: effective.rolePrompt,

    avatarId: effective.avatarId ?? "robot",
    candidateModelCodes: effective.candidateModelCodes ?? [],
    groupName: effective.groupName || null,
    builtIn: workspaceInternalAgentSeed.some((agent) => agent.agentCode === agentCode),
    platformDefined,
    maxSteps: effective.maxSteps,
    maxToolCalls: effective.maxToolCalls,
    maxParallelToolCalls: effective.maxParallelToolCalls,
    mcpAccessMode: effective.mcpAccessMode,
    name: effective.name,
    nativeToolSchemeCode: effective.nativeToolSchemeCode ?? null,
    selectedCategoryCodes,
    selectedServerCodes,
    selectedToolCodes,
    source,
    toolAssignmentMode: effective.toolAssignmentMode,
  };
}

function listWorkspaceInternalAgentRecords(workspaceCode: string) {
  return [...workspaceInternalAgentSeed, ...(workspaceInternalAgentDefinitions[PLATFORM_INTERNAL_AGENT_SCOPE] ?? []), ...(workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE ? [] : workspaceInternalAgentDefinitions[workspaceCode] ?? [])]
    .map((agent) => buildWorkspaceInternalAgentRecord(workspaceCode, agent.agentCode));
}

function validateInternalAgentPatch(payload: WorkspaceInternalAgentPolicyPayload) {
  const invalidKey = Object.keys(payload).find((key) => {
    if ([
      "toolAssignmentMode",
      "maxSteps",
      "maxToolCalls",
      "maxParallelToolCalls",
      "mcpAccessMode",
      "nativeToolSchemeCode",
      "selectedCategoryCodes",
    ].includes(key)) {
      return false;
    }
    return true;
  });

  if (invalidKey) {
    throw new Error(`Unsupported internal-agent policy field: ${invalidKey}`);
  }
}

export function listWorkspaceInternalAgentsMock(workspaceCode: string) {
  return listWorkspaceInternalAgentRecords(workspaceCode);
}

export function createWorkspaceInternalAgentMock(workspaceCode: string, payload: CreateInternalAgentPayload) {
  const agentCode = payload.agentCode.trim();
  if (!/^[a-z][a-z0-9_-]{0,63}$/.test(agentCode)) throw new Error("Invalid agent code");
  const scopes = workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE
    ? Object.keys(workspaceInternalAgentDefinitions)
    : [workspaceCode];
  if (workspaceInternalAgentSeed.some((agent) => agent.agentCode === agentCode) || systemAgentRegistry.some((agent) => agent.agentCode === agentCode)
    || listWorkspaceInternalAgentRecords(workspaceCode).some((agent) => agent.agentCode === agentCode)
    || scopes.some((scope) => workspaceInternalAgentDefinitions[scope]?.some((agent) => agent.agentCode === agentCode))) {
    throw new Error("Agent code is already in use; choose another code");
  }
  const groupName = validateInternalAgentGroupMock(workspaceCode, payload.groupName);
  const agent = { ...workspaceInternalAgentSeed[0], ...payload, groupName, agentCode, name: payload.name.trim(), description: payload.description?.trim() ?? "" };
  workspaceInternalAgentDefinitions[workspaceCode] = [...(workspaceInternalAgentDefinitions[workspaceCode] ?? []), agent];
  return buildWorkspaceInternalAgentRecord(workspaceCode, agent.agentCode);
}

export function deleteWorkspaceInternalAgentMock(workspaceCode: string, agentCode: string) {
  if (workspaceInternalAgentSeed.some((agent) => agent.agentCode === agentCode)) throw new Error("Built-in agent definitions are read-only");
  const isPlatformAgent = (workspaceInternalAgentDefinitions[PLATFORM_INTERNAL_AGENT_SCOPE] ?? []).some((agent) => agent.agentCode === agentCode);
  if (workspaceCode !== PLATFORM_INTERNAL_AGENT_SCOPE && isPlatformAgent) throw new Error("Platform agents can only be deleted in platform settings");
  const current = workspaceInternalAgentDefinitions[workspaceCode] ?? [];
  const next = current.filter((agent) => agent.agentCode !== agentCode);
  if (next.length === current.length) throw new Error(`Internal agent ${agentCode} was not found.`);
  workspaceInternalAgentDefinitions[workspaceCode] = next;
  const scopes = workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE
    ? Object.keys(workspaceOverrides)
    : [workspaceCode];
  workspaceOverrides = {
    ...workspaceOverrides,
    ...Object.fromEntries(scopes.map((scope) => [
      scope,
      (workspaceOverrides[scope] ?? []).filter((agent) => agent.agentCode !== agentCode),
    ])),
  };
}

export function patchWorkspaceInternalAgentDefinitionMock(workspaceCode: string, agentCode: string, payload: { enabled?: boolean; name?: string; description?: string; rolePrompt?: string; candidateModelCodes?: string[]; avatarId?: string; groupName?: string | null }) {
  if (workspaceCode !== PLATFORM_INTERNAL_AGENT_SCOPE && buildWorkspaceInternalAgentRecord(workspaceCode, agentCode).builtIn) throw new Error("Built-in agent definitions are read-only outside platform settings");
  const groupName = validateInternalAgentGroupMock(workspaceCode, payload.groupName);
  const patch = { ...payload, ...(groupName !== undefined ? { groupName } : {}) };
  if (groupName === undefined) delete patch.groupName;
  upsertWorkspaceInternalAgentOverride(workspaceCode, { ...getWorkspaceInternalAgentOverride(workspaceCode, agentCode), ...patch, agentCode });
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function fetchWorkspaceInternalAgentMock(workspaceCode: string, agentCode: string) {
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function patchWorkspaceInternalAgentPolicyMock(
  workspaceCode: string,
  agentCode: string,
  payload: WorkspaceInternalAgentPolicyPayload,
) {
  validateInternalAgentPatch(payload);
  buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);

  const next: InternalAgentOverride = {
    ...getWorkspaceInternalAgentOverride(workspaceCode, agentCode),
    ...payload,
    agentCode,
  };

  upsertWorkspaceInternalAgentOverride(workspaceCode, next);
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function patchWorkspaceInternalAgentMcpPolicyMock(
  workspaceCode: string,
  agentCode: string,
  payload: WorkspaceInternalAgentMcpPolicyPayload,
) {
  buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);

  const next: InternalAgentOverride = {
    ...getWorkspaceInternalAgentOverride(workspaceCode, agentCode),
    ...payload,
    agentCode,
  };

  upsertWorkspaceInternalAgentOverride(workspaceCode, next);
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function updateWorkspaceInternalAgentToolAssignmentsMock(
  workspaceCode: string,
  agentCode: string,
  toolCodes: string[],
) {
  buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);

  const next: InternalAgentOverride = {
    ...getWorkspaceInternalAgentOverride(workspaceCode, agentCode),
    agentCode,
    selectedToolCodes: normalizeWorkspaceInternalAgentSelectedTools(toolCodes),
    toolAssignmentMode: "selected_tools",
  };

  upsertWorkspaceInternalAgentOverride(workspaceCode, next);
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function updateWorkspaceInternalAgentMcpServerAssignmentsMock(
  workspaceCode: string,
  agentCode: string,
  serverCodes: string[],
) {
  buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);

  const allowedServerCodes = new Set(workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE
    ? listPlatformMcpServersMock().filter((server) => server.enabled).map((server) => server.serverCode)
    : listEffectiveEnabledWorkspaceMcpServerCodesMock(workspaceCode));
  const normalizedServerCodes = [...new Set(serverCodes)].filter((serverCode) => allowedServerCodes.has(serverCode));
  if (normalizedServerCodes.length !== [...new Set(serverCodes)].length) {
    throw new Error("One or more selected MCP servers are no longer effective in this workspace.");
  }

  const next: InternalAgentOverride = {
    ...getWorkspaceInternalAgentOverride(workspaceCode, agentCode),
    agentCode,
    mcpAccessMode: "selected_servers",
    selectedServerCodes: normalizedServerCodes,
  };

  upsertWorkspaceInternalAgentOverride(workspaceCode, next);
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function resetWorkspaceInternalAgentPolicyMock(workspaceCode: string, agentCode: string) {
  const overrides = getWorkspaceInternalAgentOverrides(workspaceCode)
    .filter((override) => override.agentCode !== agentCode);
  workspaceOverrides = {
    ...workspaceOverrides,
    [workspaceCode]: [...overrides],
  };
  return buildWorkspaceInternalAgentRecord(workspaceCode, agentCode);
}

export function listToolDomainsMock(query: ListToolsQuery = {}) {
  const normalizedSearch = query.search?.trim().toLowerCase() ?? "";
  const domains = getToolDomains();
  if (!normalizedSearch) {
    return domains.map(cloneToolDomainRecord);
  }

  return domains
    .filter((domain) => [
      domain.domainCode,
      domain.name,
      domain.description,
    ].join(" ").toLowerCase().includes(normalizedSearch))
    .map(cloneToolDomainRecord);
}

export function listToolsMock(payload: ListToolsQuery = {}) {
  const normalizedSearch = payload.search?.trim().toLowerCase() ?? "";
  const domainFilter = payload.domainCode?.trim();
  const normalizedDomainFilter = domainFilter?.toLowerCase() ?? "";

  return getTools()
    .filter((tool) => {
      if (domainFilter && tool.domainCode.toLowerCase() !== normalizedDomainFilter) {
        return false;
      }

      if (!normalizedSearch) {
        return true;
      }

      return [
        tool.toolCode,
        tool.domainCode,
        tool.name,
        tool.description,
        tool.operationKind,
      ].join(" ").toLowerCase().includes(normalizedSearch);
    })
    .map(cloneToolRecord);
}

export function listWorkspaceToolDomainsMock(query: ListToolsQuery = {}) {
  return listToolDomainsMock(query);
}

export function listWorkspaceToolsMock(payload: ListToolsQuery = {}) {
  return listToolsMock(payload);
}

export function listPlatformSystemAgentsMock() {
  return systemAgentRegistry.map((record) => cloneSystemAgentRecord(buildPlatformRecord(record)));
}

export function createPlatformSystemAgentMock(payload: SystemAgentProfilePayload) {
  const base = systemAgentRegistry.find((agent) => agent.agentCode === payload.baseAgentCode && !agent.baseAgentCode);
  if (!base || systemAgentRegistry.some((agent) => agent.agentCode === payload.agentCode)) throw new Error("System Agent is unavailable or its code is already in use");
  const record = { ...base, ...payload, platformEnabled: true, models: [{ modelId: payload.modelId, displayName: payload.modelId }] };
  systemAgentRegistry.push(record);
  return buildPlatformRecord(record);
}
export function updatePlatformSystemAgentMock(code: string, payload: Pick<SystemAgentProfilePayload, "name" | "description" | "modelId" | "reasoningEffort" | "avatarId" | "fastMode">) {
  const record = systemAgentRegistry.find((agent) => agent.agentCode === code);
  if (!record) throw new Error("System Agent configuration was not found");
  Object.assign(record, payload, { models: [{ modelId: payload.modelId, displayName: payload.modelId }] });
  return buildPlatformRecord(record);
}
export function deletePlatformSystemAgentMock(code: string) {
  systemAgentRegistry = systemAgentRegistry.filter((agent) => agent.agentCode !== code || !agent.baseAgentCode);
}

export function rescanPlatformSystemAgentsMock() {
  const scannedAt = nextScanTimestamp();
  const bases = systemAgentRegistry.filter((record) => !record.baseAgentCode);
  const scannedCount = bases.length;
  const availableCount = bases.filter((record) => record.agentCode !== "opencode").length;
  systemAgentRegistry = systemAgentRegistry
    .map((record) => ({
      ...record,
      available: (record.baseAgentCode || record.agentCode) !== "opencode",
      lastScannedAt: scannedAt,
    }))
    .filter((record) => record.available || record.baseAgentCode);

  const records = listPlatformSystemAgentsMock();
  return {
    availableCount,
    records,
    scannedCount,
    unavailableCount: scannedCount - availableCount,
  } satisfies PlatformSystemAgentRescanResult;
}

export function refreshPlatformSystemAgentModelsMock(agentCode: string) {
  const record = systemAgentRegistry.find((item) => item.agentCode === agentCode);
  if (!record) {
    throw new Error(`System agent ${agentCode} was not found.`);
  }
  return {
    agent: {
      ...cloneSystemAgentRecord(buildPlatformRecord(record)),
      modelCacheState: "READY" as const,
      modelsUpdatedAt: record.lastScannedAt,
      lastError: null,
    },
    refreshed: true,
    usedCache: false,
    cacheHit: false,
    refreshError: null,
  };
}

export function refreshWorkspaceSystemAgentModelsMock(workspaceCode: string, agentCode: string) {
  const record = systemAgentRegistry.find((item) => item.agentCode === agentCode);
  if (!record) {
    throw new Error(`System agent ${agentCode} was not found.`);
  }
  return {
    agent: {
      ...cloneWorkspaceSystemRecord(workspaceCode, record),
      modelCacheState: "READY" as const,
      modelsUpdatedAt: record.lastScannedAt,
      lastError: null,
    },
    refreshed: true,
    usedCache: false,
    cacheHit: false,
    refreshError: null,
  };
}

export function setPlatformSystemAgentEnabledMock(agentCode: string, enabled: boolean) {
  const record = systemAgentRegistry.find((item) => item.agentCode === agentCode);
  if (!record) {
    throw new Error(`System agent ${agentCode} was not found.`);
  }
  if (!record.available) {
    throw new Error(`${record.name} is unavailable and cannot be updated.`);
  }

  record.platformEnabled = enabled;
  return cloneSystemAgentRecord(buildPlatformRecord(record));
}

export function listWorkspaceSystemAgentsMock(workspaceCode: string) {
  if (!workspaceSystemAgentOverrides[workspaceCode]) {
    workspaceSystemAgentOverrides[workspaceCode] = [];
  }
  return systemAgentRegistry
    .map((record) => cloneWorkspaceSystemRecord(workspaceCode, record));
}

export function setWorkspaceSystemAgentEnabledMock(
  workspaceCode: string,
  agentCode: string,
  enabled: boolean,
) {
  const record = systemAgentRegistry.find((item) => item.agentCode === agentCode);
  if (!record) {
    throw new Error(`System agent ${agentCode} was not found.`);
  }
  if (!record.available) {
    throw new Error(`${record.name} is unavailable and cannot be updated.`);
  }

  const overrides = new Set(workspaceSystemAgentOverrides[workspaceCode] ?? []);
  if (enabled) {
    overrides.delete(agentCode);
  } else {
    overrides.add(agentCode);
  }

  workspaceSystemAgentOverrides = {
    ...workspaceSystemAgentOverrides,
    [workspaceCode]: [...overrides],
  };

  return cloneWorkspaceSystemRecord(workspaceCode, record);
}


const internalAgentGroups: Record<string, string[]> = {
  [PLATFORM_INTERNAL_AGENT_SCOPE]: ["探索", "开发", "设计", "平台"],
};
export function listInternalAgentGroupsMock(workspaceCode: string) {
  return [...new Set([...(internalAgentGroups[workspaceCode] ?? []), ...listWorkspaceInternalAgentRecords(workspaceCode).flatMap((agent) => agent.groupName ? [agent.groupName] : [])])].sort();
}
export function createInternalAgentGroupMock(workspaceCode: string, name: string) {
  name = name.trim();
  if (!name || [...name].length > 60 || /[\u0000-\u001f\u007f]/.test(name)) throw new Error("Invalid group name");
  internalAgentGroups[workspaceCode] = [...new Set([...(internalAgentGroups[workspaceCode] ?? []), name])];
  return { name };
}

export function deleteInternalAgentGroupMock(workspaceCode: string, name: string) {
  if (!listInternalAgentGroupsMock(workspaceCode).includes(name)) throw new Error("Invalid internal agent group");
  internalAgentGroups[workspaceCode] = (internalAgentGroups[workspaceCode] ?? []).filter((group) => group !== name);
  if (workspaceCode === PLATFORM_INTERNAL_AGENT_SCOPE) {
    for (const agent of workspaceInternalAgentSeed) if (agent.groupName === name) agent.groupName = null;
    workspaceInternalAgentDefinitions[workspaceCode] = (workspaceInternalAgentDefinitions[workspaceCode] ?? []).map((agent) => agent.groupName === name ? { ...agent, groupName: null } : agent);
  } else {
    const members = listWorkspaceInternalAgentRecords(workspaceCode).filter((agent) => agent.groupName === name);
    for (const agent of members) {
      upsertWorkspaceInternalAgentOverride(workspaceCode, {
        ...getWorkspaceInternalAgentOverride(workspaceCode, agent.agentCode),
        agentCode: agent.agentCode,
        groupName: null,
      });
      workspaceInternalAgentDefinitions[workspaceCode] = (workspaceInternalAgentDefinitions[workspaceCode] ?? []).map((definition) => definition.agentCode === agent.agentCode ? { ...definition, groupName: null } : definition);
    }
  }
}

function validateInternalAgentGroupMock(workspaceCode: string, value: string | null | undefined) {
  if (value == null) return undefined;
  const name = value.trim();
  if (name && !listInternalAgentGroupsMock(workspaceCode).includes(name)) throw new Error("Invalid internal agent group");
  return name;
}
