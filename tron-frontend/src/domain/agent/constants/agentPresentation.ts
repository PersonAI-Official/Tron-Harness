import type { TFunction } from "i18next";

import type {
  WorkspaceInternalAgentRecord,
  WorkspaceSystemAgentRecord,
} from "@/domain/agent/model";

const internalAgentCatalogKeyByCode: Record<string, string> = {
  "main-agent": "mainAgent",
  "explore-agent": "explore",
  "tron-agent": "tronAgent",
};

const defaultInternalAgentNamesByCode: Record<string, string[]> = {
  "main-agent": ["Main Agent"],
  "explore-agent": ["Explore Agent", "探索智能体"],
  "tron-agent": ["Tron Agent", "平台智能体", "Platform Agent"],
};

const internalAgentGroupCatalogKeyByName: Record<string, string> = {
  "主智能体": "mainAgent",
  "探索": "explore",
  "开发": "development",
  "设计": "design",
  "平台": "platform",
  "Platform": "platform",
};

const systemAgentCatalogKeyByCode: Record<string, string> = {
  codex: "codex",
  opencode: "opencode",
  dsh: "dsh",
  agy: "agy",
};

export function translateInternalAgentName(t: TFunction, agent: WorkspaceInternalAgentRecord) {
  const key = defaultInternalAgentNamesByCode[agent.agentCode]?.includes(agent.name)
    ? internalAgentCatalogKeyByCode[agent.agentCode]
    : undefined;
  return key
    ? t(`pages:workspaceAgents.internal.catalog.${key}.name`, { defaultValue: agent.name })
    : agent.name;
}

export function translateInternalAgentGroupName(t: TFunction, name: string) {
  const key = internalAgentGroupCatalogKeyByName[name];
  return key
    ? t(`pages:workspaceAgents.internal.groups.catalog.${key}`, { defaultValue: name })
    : name;
}

export function translateInternalAgentDescription(t: TFunction, agent: WorkspaceInternalAgentRecord) {
  const defaults: Record<string, string[]> = {
    "main-agent": ["Primary workspace internal agent with access to platform business tools.", "Primary platform internal agent used for workspace chat runtime policy."],
    "explore-agent": ["Built-in agent for read-only exploration.", "只读探索任务使用的内置智能体。"],
    "tron-agent": ["Built-in platform agent for CRUD management of Tron platform resources, configuration and data.", "专注 Tron 平台资源、配置与数据增删改查的内置平台智能体。"],
  };
  const key = defaults[agent.agentCode]?.includes(agent.description) ? internalAgentCatalogKeyByCode[agent.agentCode] : undefined;
  return key
    ? t(`pages:workspaceAgents.internal.catalog.${key}.description`, { defaultValue: agent.description })
    : agent.description;
}

export function translateSystemAgentDescription(t: TFunction, agent: Pick<WorkspaceSystemAgentRecord, "agentCode" | "baseAgentCode" | "description">) {
  const defaults: Record<string, string[]> = {
    dsh: ["DeepSeek Harness CLI agent runtime."],
    agy: ["Antigravity CLI agent runtime."],
    codex: ["OpenAI Codex CLI agent runtime.", "OpenAI coding agent runtime used for structured feature delivery."],
    opencode: ["OpenCode CLI agent runtime.", "Local CLI coding agent kept as a platform-level fallback executor."],
  };
  const baseCode = agent.baseAgentCode || agent.agentCode;
  const key = defaults[baseCode]?.includes(agent.description) ? systemAgentCatalogKeyByCode[baseCode] : undefined;
  return key
    ? t(`pages:workspaceAgents.table.catalog.${key}.description`, { defaultValue: agent.description })
    : agent.description;
}

export function translateSystemAgentSource(
  t: TFunction,
  source: WorkspaceSystemAgentRecord["source"],
) {
  if (source === "System Scan") {
    return t("pages:workspaceAgents.table.values.systemScan", { defaultValue: source });
  }
  return source;
}

export function translateInheritedFrom(
  t: TFunction,
  inheritedFrom: WorkspaceSystemAgentRecord["inheritedFrom"],
) {
  if (inheritedFrom === "Platform") {
    return t("pages:workspaceAgents.table.values.inheritedPlatform", { defaultValue: inheritedFrom });
  }
  return inheritedFrom;
}
