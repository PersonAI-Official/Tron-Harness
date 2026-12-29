import { ChatAttachmentButton } from "../components/ChatAttachmentButton";
import { contextBlockName, type ContextBlockUpdateMode } from "@/shared/context/contextBlockPresentation";
import { ContextBlockHelp } from "@/shared/context/ContextBlockHelp";
import { useContextBlockCatalog, type ContextBlockCatalog } from "@/shared/context/useContextBlockCatalog";
import {
  FileArchive,
  FileText,
  Bot,
  Copy,
  CheckCircle2,
  CircleAlert,
  LoaderCircle,
  Check,
  ChevronDown,
} from "lucide-react";
import { ShinyText } from "@/shared/motion";
import { createTronMockChatAdapter } from "@/domain/chat/mock/adapter";
import { ChatSubagentsPanel } from "../components/ChatSubagentsPanel";
import { useChatSubagents } from "../hooks/useChatSubagents";
import { useTabPanelRegistry, useTabPanelScopeId } from "@/shared/layout/content/TabPanelRegistry";
import { useOpenRightSidebar } from "@/shared/hooks/useOpenRightSidebar";
import { useFileTabsStore } from "@/store/fileTabsStore";
import { useNavigationStore } from "@/store/navigationStore";
import { useTabVisibility } from "@/components/editable-tabs";
import { AgentTerminalSessionContext } from "../terminal/AgentTerminalToolCard";
import { AgentTerminalTab } from "../terminal/AgentTerminalPanel";
import { ChatSessionOverviewPanel } from "@/domain/chat/components/ChatSessionOverviewPanel";
import { useSessionRuntimeProcesses } from "@/domain/chat/overview/useSessionRuntimeProcesses";
import { useCallback, useEffect, useMemo, useRef, useState, type ChangeEvent } from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";

import { Badge } from "@/components/ui/badge";
import { InfoTooltip } from "@/components/info-tooltip";
import { useWorkspaceSpaces, useTabPanelConfig, useTheme, type TargetPageFrameInspectionResult, useRightPanelTabs } from "@/shared";

import { toastManager, useToast } from "@/components/ui/toast";
import { MarkdownLink } from "@/components/markdown-link";
import { DesktopBridge } from "@/shared/desktop/DesktopBridge";
import { cn } from "@/shared/lib/utils";
import { CHAT_SESSIONS_REMOVED_EVENT, MODEL_PROVIDERS_UPDATED_EVENT } from "@/shared/lib/shellEvents";
import { CAPABILITY_RESOURCES_CHANGED } from "@/domain/skill/api/skillApi";
import {
  ModelSetupGuideNotice,
  useModelSetupNavigation,
} from "@/domain/model/components/ModelSetupGuide";
import { useModelReadiness } from "@/domain/model/hooks/useModelReadiness";
import {
  branchChatSession,
  createChatSession,
  useChatAguiEvents,
  useChatAguiProtocolEvents,
  cancelChatSessionGoal,
  clearChatSessionGoal,
  pauseChatSessionGoal,
  resumeChatSessionGoal,
  setChatSessionGoal,
  updateChatSessionGoal,
  useChatLatestCompactionState,
  useChatMessageListBySession,
  useChatSessionLatestGoalState,
  useChatSessionGroupList,
  useChatGeneratedTitle,
  useChatWorkRailLabels,
  useChatHistoryLabels,
} from "@/domain/chat/hooks";
import { useLocalProfile } from "@/store/profileStore";
import { useTranslation } from "react-i18next";
import { panelTabId, useTabStore } from "@/store/tabStore";
import { INTERNAL_AGENT_REGISTRY_CHANGED_EVENT } from "@/domain/agent/model";
import {
  fetchWorkspaceInternalAgents,
  fetchWorkspaceSystemAgents,
  refreshWorkspaceSystemAgentModels,
} from "@/domain/agent/api";
import {
  listWorkspaceInternalAgentsMock,
  listWorkspaceSystemAgentsMock,
  refreshWorkspaceSystemAgentModelsMock,
} from "@/domain/agent/mock";
import {
  systemAgentModelPresentation,
  type SystemAgentModelCacheState,
  type SystemAgentModelRecord,
  type WorkspaceInternalAgentRecord,
  type WorkspaceSystemAgentRecord,
} from "@/domain/agent/model";
import { fetchModelSelectOptions } from "@/domain/model/api";
import { autoModelRoutes } from "@/domain/model/constants/autoModelRoutes";
import { applyCurrentLocaleHeader } from "@/i18n";
import type {
  ModelSelectOption,
  ModelSelection,
  ReasoningEffort,
} from "@/domain/model/model";
import { reasoningEffortOptions } from "@/domain/model/constants/modelPageOptions";
import { isApiError, requestApi } from "@/shared/api/httpClient";
import { approveSessionPlan, chatApiEndpoints } from "@/domain/chat/api";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { useAguiWorkReplayPreferences } from "@/domain/settings/model/aguiWorkReplayPreferences";
import { AgentChatWindow, type AgentChatSubmitter } from "@/domain/chat/components/AgentChatWindow";
import { ChatWorkingDirectoryControl } from "@/domain/chat/components/ChatWorkingDirectoryControl";
import { useDirectories } from "@/domain/directory/hooks/useDirectories";
import { ChatDraftResources } from "../model/chatDraftResources";
import { ChatExecutionModeSelector } from "../components/ChatExecutionModeSelector";
import { ChatArtifactPreviewDialog } from "../components/ChatArtifactPreviewDialog";
import { ChatPlanReviewCard } from "../components/ChatPlanReviewCard";
import { ChatSessionPlanPanel } from "../components/ChatSessionPlanPanel";
import { ChatModelEffortSelector } from "../components/ChatModelEffortSelector";
import { useChatExecutionMode } from "../hooks/useChatExecutionMode";
import { useSessionPlan } from "../hooks/useSessionPlan";
import type { ChatSessionArtifactItem, ChatSessionPlanDetail } from "../model/ChatSessionPlan";
import { useCreateChatTab } from "@/shared/layout/chat/hooks/useCreateChatTab";
import { ContextDetailPreview, contextDetailRawValue, type ContextDetailBlock } from "@/domain/chat/components/ContextDetailPreview";
import { useSavedContextAssembly } from "../hooks/useSavedContextAssembly";
import { useChatHistoryUsage } from "../hooks/useChatHistoryUsage";
import type { ChatUsageSummaryView } from "../model/chatHistoryUsage";
import { useContextModelLabel } from "../hooks/useContextModelLabel";
import { useChatContextRefreshInterval } from "../hooks/useChatContextRefreshInterval";
import { contextAssemblySnapshot, type ContextAssemblySnapshot } from "../model/contextAssemblyReport";
import { contextBudgetBorrowing } from "../model/contextBudgetBorrowing";
import { createInternalChatAdapter } from "@tron/chat-internal-adapter";
import {
  capabilityPatchForRoute,
  getSessionCapabilityContext,
  mergeCapabilityContext,
  packPageOriginFrom,
  pageContextFromPackPageSession,
  rememberSessionCapabilityContext,
} from "../capabilityPageContext";
import {
  type ChatAttachmentLabels,
  type ChatUserInputLabels,
  type ChatRuntimeRunState,
  type ChatSession as RuntimeChatSession,
} from "@tron/chat-core";
import { contextBlockPlacements, truncateLabel, type ChatArtifactItem as UiChatArtifactItem, type ContextBlockPlacement } from "@personai/agent-ui-chat-core";
import { inferChatAgentCodeFromModel } from "../model/chatAgentCode";
import type {
  ChatAguiEvent,
  ChatAguiStreamEvent,
  ChatMessage,
  ChatSessionCompaction,
  ChatSessionGoalView,
  ChatSessionGoalCommand,
  ChatSession,
  ChatSessionGroup,
  ChatMessageAttachment,
  ChatContextBudgetBreakdown,
  ChatTokenEstimateSnapshot,
  ChatTokenUsage,
  ChatUsageAuditSnapshot,
  SendChatMessageInput,
  SetChatSessionGoalInput,
  UpdateChatSessionGoalInput,
} from "@/domain/chat/model";
import { type EditableTab } from "@/components/editable-tabs";
import { useInspection } from "../hooks/useInspection";
import {
  downloadChatSessionAttachment,
  uploadChatSessionAttachment,
} from "../api/chatAttachmentApi";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";


function useStableCallback<TArgs extends unknown[], TResult>(
  callback: (...args: TArgs) => TResult,
): (...args: TArgs) => TResult {
  const callbackRef = useRef(callback);
  callbackRef.current = callback;
  return useCallback((...args: TArgs) => callbackRef.current(...args), []);
}

const chatSessionModelSelectionStorageKey = "tron.chat.session.model.selection";

function sessionModelSelectionKey(sessionCode: string, agentCode: string) {
  return `${sessionCode}::${agentCode.trim().toLowerCase() || "main-agent"}`;
}

function readChatSessionModelSelections() {
  if (typeof window === "undefined") return {} as Record<string, string>;
  try {
    const raw = window.localStorage.getItem(chatSessionModelSelectionStorageKey);
    if (!raw) return {} as Record<string, string>;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {} as Record<string, string>;
    const selections: Record<string, string> = {};
    Object.entries(parsed).forEach(([sessionCode, optionCode]) => {
      if (typeof optionCode !== "string" || !optionCode.trim()) return;
      selections[sessionCode.includes("::") ? sessionCode : `${sessionCode}::main-agent`] = optionCode;
    });
    return selections;
  } catch {
    return {} as Record<string, string>;
  }
}

function writeChatSessionModelSelections(selections: Record<string, string>) {
  if (typeof window === "undefined") return;
  try {
    if (!Object.keys(selections).length) {
      window.localStorage.removeItem(chatSessionModelSelectionStorageKey);
      return;
    }
    window.localStorage.setItem(chatSessionModelSelectionStorageKey, JSON.stringify(selections));
  } catch {
    // Ignore local persistence failures and keep in-memory behavior.
  }
}

function shouldAutoFocusChatComposer() {
  if (typeof window === "undefined") return false;
  if (typeof window.matchMedia !== "function") {
    return window.innerWidth >= 1024;
  }
  return window.matchMedia("(min-width: 1024px)").matches
    || window.matchMedia("(hover: hover) and (pointer: fine)").matches;
}




type ChatSessionSourceTab = "chat" | "automation" | "task" | "capability";

const defaultChatSessionSourceTab: ChatSessionSourceTab = "chat";
const chatSessionSourceTabStorageKey = "tron.chat.activeSourceTab";

function normalizedSessionSource(value: string | null | undefined) {
  return value?.trim().toLowerCase() ?? "";
}

function parseChatSessionSourceTab(value: string | null | undefined): ChatSessionSourceTab | undefined {
  const source = normalizedSessionSource(value);
  if (source === "chat" || source === "automation" || source === "task" || source === "capability") return source;
  return undefined;
}

function writeStoredChatSessionSourceTab(sourceTab: ChatSessionSourceTab) {
  if (typeof window === "undefined") return;
  window.sessionStorage.setItem(chatSessionSourceTabStorageKey, sourceTab);
}

function readInspectionString(dom: Record<string, unknown>, key: string) {
  const value = dom[key];
  return typeof value === "string" ? value : "";
}

function inspectionSubmitMode(result: TargetPageFrameInspectionResult) {
  return readInspectionString(result.dom, "submitMode") === "compose" ? "compose" : "send";
}

function inspectionMessageContent(result: TargetPageFrameInspectionResult) {
  return result.remark.trim() || readInspectionString(result.dom, "remark").trim();
}

function sourceTabFromValues(
  sourceType: string | null | undefined,
  sourceCode: string | null | undefined,
  taskCode: string | null | undefined,
  groupTitle?: string,
): ChatSessionSourceTab {
  const source = normalizedSessionSource(sourceType);
  if (source === "pack_page") return "capability";
  if (source === "task") return "task";
  if (source === "automation") return "automation";
  if (taskCode?.trim()) return "task";

  const code = normalizedSessionSource(sourceCode);
  const title = normalizedSessionSource(groupTitle);
  if (code.startsWith("automation") || title === "automation" || title.startsWith("automation:")) return "automation";
  return "chat";
}

function sourceTabForGroup(group: ChatSessionGroup): ChatSessionSourceTab {
  const firstSession = group.sessions[0];
  return sourceTabFromValues(
    group.sourceType ?? firstSession?.sourceType,
    group.sourceCode ?? firstSession?.sourceCode,
    group.taskCode ?? firstSession?.taskCode,
    group.taskTitle,
  );
}

function sourceTabForSessionCode(groups: ChatSessionGroup[], sessionCode: string): ChatSessionSourceTab | undefined {
  const group = groups.find((item) => item.sessions.some((session) => session.sessionCode === sessionCode));
  return group ? sourceTabForGroup(group) : undefined;
}

async function copyPlainText(value: string) {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(value);
    return;
  }

  const textarea = document.createElement("textarea");
  textarea.value = value;
  textarea.setAttribute("readonly", "true");
  textarea.style.position = "fixed";
  textarea.style.left = "-9999px";
  document.body.appendChild(textarea);
  textarea.select();
  const copied = document.execCommand("copy");
  document.body.removeChild(textarea);
  if (!copied) throw new Error("Clipboard copy failed");
}

function firstSessionForSourceTab(groups: ChatSessionGroup[], sourceTab: ChatSessionSourceTab) {
  return groups
    .filter((group) => sourceTabForGroup(group) === sourceTab)
    .flatMap((group) => group.sessions)[0];
}

function findSession(groups: ChatSessionGroup[], sessionCode: string) {
  return groups
    .flatMap((group) => group.sessions)
    .find((session) => session.sessionCode === sessionCode);
}

/** PersonAI threads are marked `__assistant:{code}`; chat routes scope them by X-Assistant-Code. */
function assistantCodeOfSession(session: ChatSession) {
  const source = session.sourceCode?.match(/^__assistant:(.+)$/)?.[1];
  return source || undefined;
}

function orderSessionGroups(groups: ChatSessionGroup[]) {
  return [...groups].sort((left, right) => {
    if ((left.pendingUserInputCount ?? 0) !== (right.pendingUserInputCount ?? 0)) {
      return (right.pendingUserInputCount ?? 0) - (left.pendingUserInputCount ?? 0);
    }
    if (!left.taskCode && right.taskCode) return -1;
    if (left.taskCode && !right.taskCode) return 1;
    return left.taskTitle.localeCompare(right.taskTitle);
  });
}

function sessionGroupIdentityKey(
  sourceType: string | null | undefined,
  sourceCode: string | null | undefined,
  taskCode: string | null | undefined,
) {
  // Mirror the backend grouping key exactly: source type + source code + task
  // code (case-insensitive). The title is presentation, never part of the key.
  return [
    (sourceType ?? "Manual").trim().toUpperCase(),
    sourceCode ?? "",
    taskCode ?? "",
  ].join("\u0000");
}

function sessionGroupKey(group: ChatSessionGroup) {
  const first = group.sessions[0];
  return sessionGroupIdentityKey(
    group.sourceType ?? first?.sourceType,
    group.sourceCode ?? first?.sourceCode,
    group.taskCode ?? first?.taskCode,
  );
}

function sessionGroupTypeForSession(session: ChatSession) {
  const sourceType = (session.sourceType ?? "Manual").trim().toUpperCase();
  if (session.taskCode) return session.taskCode;
  if (sourceType === "PACK_PAGE") return session.sourceCode ?? "PACK_PAGE";
  if (sourceType === "AUTOMATION") return "Automation";
  if (sourceType === "TASK") return "Task";
  if (sourceType === "TERMINAL") return "Terminal";
  return "Chat";
}

/**
 * Chat origins that may bind a working directory, mirroring the backend
 * `create_session` bindable rule: user-owned chats (`MANUAL`) and capability
 * page chats (`PACK_PAGE`). Task/automation/terminal origins stay fixed.
 */
function supportsWorkingDirectory(sourceType: string | null | undefined): boolean {
  const normalized = (sourceType ?? "").trim().toUpperCase();
  return normalized === "MANUAL" || normalized === "PACK_PAGE";
}

function sessionGroupKeyForSession(session: ChatSession) {
  return sessionGroupIdentityKey(session.sourceType, session.sourceCode, session.taskCode);
}

function insertSession(groups: ChatSessionGroup[], session: ChatSession): ChatSessionGroup[] {
  const groupKey = sessionGroupKeyForSession(session);
  let inserted = false;
  const nextGroups = groups.map((group) => {
    const currentKey = sessionGroupKey(group);
    if (currentKey !== groupKey) return group;
    inserted = true;
    return {
      ...group,
      sessions: [session, ...group.sessions.filter((item) => item.sessionCode !== session.sessionCode)],
    };
  });

  if (inserted) return orderSessionGroups(nextGroups);

  return orderSessionGroups([
    {
      taskCode: session.taskCode,
      sourceCode: session.sourceCode,
      sourceType: session.sourceType,
      taskTitle: sessionGroupTypeForSession(session),
      sessions: [session],
    },
    ...nextGroups,
  ]);
}

function replaceSession(groups: ChatSessionGroup[], session: ChatSession): ChatSessionGroup[] {
  return orderSessionGroups(groups.map((group) => ({
    ...group,
    sessions: group.sessions.map((item) => (
      item.sessionCode === session.sessionCode ? session : item
    )),
  })));
}



type TranscriptAguiEvent = ChatAguiEvent | ChatAguiStreamEvent;

function aguiEventMetadata(event: TranscriptAguiEvent) {
  if (!("metadata" in event) || typeof event.metadata !== "object" || event.metadata === null) {
    return null;
  }
  return event.metadata as Record<string, string>;
}

function latestEventValue(events: TranscriptAguiEvent[], key: string) {
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const metadata = aguiEventMetadata(events[index]);
    if (metadata?.[key]) return metadata[key];
  }
  return null;
}

function contextValue(value: string | null | undefined) {
  const trimmed = value?.trim();
  return trimmed && trimmed !== "unavailable" ? trimmed : null;
}


function tokenField(value: number | null | undefined) {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function tokenFieldFromMetadata(value: string | null | undefined) {
  if (!value) return null;
  const normalized = value.replaceAll(",", "").trim();
  if (!normalized) return null;
  const parsed = Number.parseInt(normalized, 10);
  return Number.isFinite(parsed) ? parsed : null;
}

function normalizeUsageEstimate(parsed: Partial<ChatTokenEstimateSnapshot> | null | undefined): ChatTokenEstimateSnapshot | null {
  if (typeof parsed?.estimatedInputTokens !== "number") return null;
  if (typeof parsed.messageTokenEstimate !== "number") return null;
  if (typeof parsed.toolSchemaTokenEstimate !== "number") return null;
  return {
    checkpointCode: parsed.checkpointCode ?? null,
    contextWindowLimit: tokenField(parsed.contextWindowLimit),
    effectiveInputBudget: tokenField(parsed.effectiveInputBudget),
    estimator: parsed.estimator ?? "unicode_estimate",
    estimatedInputTokens: parsed.estimatedInputTokens,
    messageTokenEstimate: parsed.messageTokenEstimate,
    modelCode: parsed.modelCode ?? "",
    modelName: parsed.modelName ?? "",
    modelProtocol: parsed.modelProtocol ?? "",
    outputTokenReserve: tokenField(parsed.outputTokenReserve),
    overBudget: Boolean(parsed.overBudget),
    compactionTriggerReached: Boolean(parsed.compactionTriggerReached),
    rebased: Boolean(parsed.rebased),
    toolSchemaTokenEstimate: parsed.toolSchemaTokenEstimate,
    usageConfidence: parsed.usageConfidence ?? "estimated",
    usageSource: parsed.usageSource ?? "local_estimate",
  };
}

export function normalizeContextBudgetBreakdown(parsed: Partial<ChatContextBudgetBreakdown> | null | undefined): ChatContextBudgetBreakdown | null {
  if (typeof parsed?.estimatedInputTokens !== "number") return null;
  return {
    checkpointBudgetTokens: tokenField(parsed.checkpointBudgetTokens),
    checkpointTokens: tokenField(parsed.checkpointTokens) ?? 0,
    compressedHistoryTokens: tokenField(parsed.compressedHistoryTokens) ?? 0,
    compactionTriggerRatioBps: tokenField(parsed.compactionTriggerRatioBps),
    compactionTriggerReached: Boolean(parsed.compactionTriggerReached),
    compactionTriggerTokens: tokenField(parsed.compactionTriggerTokens),
    contextWindowLimit: tokenField(parsed.contextWindowLimit),
    currentSessionHistoryBudgetTokens: tokenField(parsed.currentSessionHistoryBudgetTokens),
    effectiveInputBudget: tokenField(parsed.effectiveInputBudget),
    effectiveRetainedHistoryTokens: tokenField(parsed.effectiveRetainedHistoryTokens),
    estimatedInputTokens: parsed.estimatedInputTokens,
    inputBudgetExceeded: Boolean(parsed.inputBudgetExceeded),
    outputTokenReserve: tokenField(parsed.outputTokenReserve),
    applicationContextTokens: tokenField(parsed.applicationContextTokens) ?? 0,
    promptPrefixBudgetTokens: tokenField(parsed.promptPrefixBudgetTokens),
    promptPrefixMaxRatioBps: tokenField(parsed.promptPrefixMaxRatioBps),
    promptPrefixMaxTokens: tokenField(parsed.promptPrefixMaxTokens),
    promptPrefixTokens: tokenField(parsed.promptPrefixTokens) ?? 0,
    rawTailStartSeq: tokenField(parsed.rawTailStartSeq),
    rawTailTranscriptTokens: tokenField(parsed.rawTailTranscriptTokens) ?? 0,
    recentTranscriptTokens: tokenField(parsed.recentTranscriptTokens) ?? 0,
    retainedHistoryRatioBps: tokenField(parsed.retainedHistoryRatioBps),
    toolSchemaBudgetTokens: tokenField(parsed.toolSchemaBudgetTokens),
    toolSchemaTokens: tokenField(parsed.toolSchemaTokens) ?? 0,
    workingStateBudgetTokens: tokenField(parsed.workingStateBudgetTokens),
    workingStateTokens: tokenField(parsed.workingStateTokens) ?? 0,
  };
}

function normalizeTokenUsage(parsed: Partial<ChatTokenUsage> | null | undefined): ChatTokenUsage | null {
  if (typeof parsed?.inputTokens !== "number") return null;
  if (typeof parsed.outputTokens !== "number") return null;
  if (typeof parsed.totalTokens !== "number") return null;
  return {
    cachedInputTokens: tokenField(parsed.cachedInputTokens),
    inputTokens: parsed.inputTokens,
    outputTokens: parsed.outputTokens,
    reasoningTokens: tokenField(parsed.reasoningTokens),
    totalTokens: parsed.totalTokens,
  };
}

function parsedUsageEstimate(value: string | null | undefined): ChatTokenEstimateSnapshot | null {
  if (!value) return null;
  try {
    return normalizeUsageEstimate(JSON.parse(value) as Partial<ChatTokenEstimateSnapshot>);
  } catch {
    return null;
  }
}

function parsedContextBudgetBreakdown(value: string | null | undefined): ChatContextBudgetBreakdown | null {
  if (!value) return null;
  try {
    return normalizeContextBudgetBreakdown(JSON.parse(value) as Partial<ChatContextBudgetBreakdown>);
  } catch {
    return null;
  }
}

function parsedUsageAudit(value: string | null | undefined): ChatUsageAuditSnapshot | null {
  if (!value) return null;
  try {
    const parsed = JSON.parse(value) as Partial<ChatUsageAuditSnapshot>;
    const requestEstimate = normalizeUsageEstimate(parsed.requestEstimate);
    if (!requestEstimate) return null;
    return {
      cumulativeRunUsage: normalizeTokenUsage(parsed.cumulativeRunUsage),
      inputTokenDelta: typeof parsed.inputTokenDelta === "number" ? parsed.inputTokenDelta : null,
      inputTokenRatio: typeof parsed.inputTokenRatio === "number" ? parsed.inputTokenRatio : null,
      providerUsage: normalizeTokenUsage(parsed.providerUsage),
      requestEstimate,
      responseId: parsed.responseId ?? null,
      usageConfidence: parsed.usageConfidence ?? "unavailable",
      usageSource: parsed.usageSource ?? "unavailable",
    };
  } catch {
    return null;
  }
}

function latestUsageEstimateFromEvents(events: TranscriptAguiEvent[]) {
  return parsedUsageEstimate(latestEventValue(events, "usage_estimate_json"))
    ?? parsedUsageEstimate(latestEventValue(events, "usageEstimate"));
}

function latestUsageAuditFromEvents(events: TranscriptAguiEvent[]) {
  return parsedUsageAudit(latestEventValue(events, "usage_audit_json"));
}

function sessionProviderUsageFromEvents(events: TranscriptAguiEvent[]): ChatTokenUsage | null {
  const seen = new Set<string>();
  const totals = { inputTokens: 0, outputTokens: 0, totalTokens: 0 };
  let hasUsage = false;
  let cachedInputTokens = 0;
  let hasCachedInput = false;
  let reasoningTokens = 0;
  let hasReasoning = false;

  events.forEach((event) => {
    const metadata = aguiEventMetadata(event);
    const audit = parsedUsageAudit(metadata?.usage_audit_json);
    const usage = audit?.providerUsage;
    if (!usage) return;

    const eventId = "id" in event && typeof event.id === "string" ? event.id : "";
    const key = eventId || [
      aguiEventRunCode(event),
      aguiEventTime(event),
      audit.responseId ?? "",
      usage.inputTokens,
      usage.outputTokens,
      usage.totalTokens,
    ].join("\u0000");
    if (seen.has(key)) return;
    seen.add(key);

    hasUsage = true;
    totals.inputTokens += usage.inputTokens;
    totals.outputTokens += usage.outputTokens;
    totals.totalTokens += usage.totalTokens;
    if (usage.cachedInputTokens != null) {
      hasCachedInput = true;
      cachedInputTokens += usage.cachedInputTokens;
    }
    if (usage.reasoningTokens != null) {
      hasReasoning = true;
      reasoningTokens += usage.reasoningTokens;
    }
  });

  if (!hasUsage) return null;
  return {
    ...totals,
    cachedInputTokens: hasCachedInput ? cachedInputTokens : null,
    reasoningTokens: hasReasoning ? reasoningTokens : null,
  };
}

const contextEventPayloadCache = new WeakMap<TranscriptAguiEvent, Record<string, unknown> | null>();

function shortTermMemoryEventPayload(event: TranscriptAguiEvent): Record<string, unknown> | null {
  if (contextEventPayloadCache.has(event)) return contextEventPayloadCache.get(event) ?? null;
  if ("value" in event && typeof event.value === "object" && event.value !== null) {
    return event.value as Record<string, unknown>;
  }
  const encoded = aguiEventMetadata(event)?.context_event_json;
  if (!encoded) return null;
  try {
    const parsed = JSON.parse(encoded) as unknown;
    const payload = typeof parsed === "object" && parsed !== null
      ? parsed as Record<string, unknown>
      : null;
    contextEventPayloadCache.set(event, payload);
    return payload;
  } catch {
    return null;
  }
}

export function latestContextBudgetBreakdownFromEvents(events: TranscriptAguiEvent[]) {
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const payload = shortTermMemoryEventPayload(events[index]);
    const breakdown = payload?.budgetBreakdown;
    if (typeof breakdown === "object" && breakdown !== null) {
      const normalized = normalizeContextBudgetBreakdown(
        breakdown as Partial<ChatContextBudgetBreakdown>,
      );
      if (normalized) return normalized;
    }
    const normalized = parsedContextBudgetBreakdown(
      aguiEventMetadata(events[index])?.budgetBreakdown,
    );
    if (normalized) return normalized;
  }
  return null;
}

function latestContextAssemblyFromEvents(events: TranscriptAguiEvent[]) {
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const event = events[index];
    const payload = shortTermMemoryEventPayload(event);
    const snapshot = contextAssemblySnapshot(payload);
    if (snapshot) return {
      snapshot,
      breakdown: normalizeContextBudgetBreakdown(payload?.budgetBreakdown as Partial<ChatContextBudgetBreakdown> | undefined),
    };
    // A following model-requested event also carries budgetBreakdown; it must
    // not hide the full report emitted immediately before that request.
    if (payload?.budgetBreakdown && "name" in event
      && event.name === "tron.short_term_memory.context.assembled") break;
  }
  return { snapshot: null, breakdown: latestContextBudgetBreakdownFromEvents(events) };
}

function chatTokenUsage(messages: ChatMessage[]) {
  const assistantMessages = messages.filter((message) => message.role === "ASSISTANT");
  let hasUsage = false;
  let input = 0;
  let output = 0;
  let total = 0;

  assistantMessages.forEach((message) => {
    const inputTokens = tokenField(message.inputTokens);
    const outputTokens = tokenField(message.outputTokens);
    const totalTokens = tokenField(message.totalTokens);
    if (inputTokens == null && outputTokens == null && totalTokens == null) return;

    hasUsage = true;
    input += inputTokens ?? 0;
    output += outputTokens ?? 0;
    total += totalTokens ?? (inputTokens ?? 0) + (outputTokens ?? 0);
  });

  return {
    input: hasUsage ? input : null,
    output: hasUsage ? output : null,
    total: hasUsage ? total : null,
  };
}


function formatCompactTokenCount(value: number | null | undefined) {
  if (value == null) return "-";
  const absolute = Math.abs(value);
  if (absolute >= 1_000_000) {
    return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 }).format(value / 1_000_000)}m`;
  }
  if (absolute >= 1_000) {
    return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: absolute < 10_000 ? 1 : 0 }).format(value / 1_000)}k`;
  }
  return new Intl.NumberFormat("en-US").format(value);
}

function formatTokenLimit(usedTokens: number | null | undefined, limitTokens: number | null | undefined) {
  const used = formatCompactTokenCount(usedTokens);
  const limit = limitTokens == null ? "-" : formatCompactTokenCount(limitTokens);
  return `${used} / ${limit}`;
}

function contextPercent(usedTokens: number | null | undefined, limitTokens: number | null | undefined) {
  if (usedTokens == null || limitTokens == null || limitTokens <= 0) return 0;
  return Math.min(100, Math.max(0, (usedTokens / limitTokens) * 100));
}

function formatPercent(value: number | null | undefined) {
  if (value == null || !Number.isFinite(value)) return "-";
  return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: value < 10 ? 1 : 0 }).format(value)}%`;
}


function contextStatusTone(estimate: ChatTokenEstimateSnapshot | null, breakdown: ChatContextBudgetBreakdown | null): BadgeToneName {
  if (estimate?.overBudget || breakdown?.inputBudgetExceeded) return "error";
  if (estimate?.compactionTriggerReached || breakdown?.compactionTriggerReached) return "warning";
  return "success";
}

function contextStatusLabel(estimate: ChatTokenEstimateSnapshot | null, breakdown: ChatContextBudgetBreakdown | null, translate: (key: string) => string) {
  if (estimate?.overBudget || breakdown?.inputBudgetExceeded) return translate("chat.shortTermMemory.contextPanel.overBudget");
  if (estimate?.compactionTriggerReached || breakdown?.compactionTriggerReached) return translate("chat.shortTermMemory.contextPanel.nearCompaction");
  return null;
}

function contextWindowLimitFromSources(
  model: ChatModelOption | null | undefined,
  selectedModel: ChatModelOption | null | undefined,
  events: TranscriptAguiEvent[],
) {
  const metadataWindow = tokenFieldFromMetadata(
    contextValue(latestEventValue(events, "contextWindowTokens"))
    ?? contextValue(latestEventValue(events, "context_window_tokens"))
    ?? contextValue(latestEventValue(events, "contextWindowLimit"))
    ?? contextValue(latestEventValue(events, "context_window_limit")),
  );
  return model?.contextWindowTokens ?? selectedModel?.contextWindowTokens ?? metadataWindow ?? null;
}

function aguiEventType(event: TranscriptAguiEvent) {
  if (typeof event.type === "string") return event.type;
  if ("eventName" in event && typeof event.eventName === "string") return event.eventName;
  return "";
}

function aguiEventTime(event: TranscriptAguiEvent) {
  if ("occurredAt" in event && typeof event.occurredAt === "string") return event.occurredAt;
  if ("timestamp" in event && typeof event.timestamp === "number") return new Date(event.timestamp).toISOString();
  return new Date().toISOString();
}

function aguiEventRunCode(event: TranscriptAguiEvent) {
  if ("runId" in event && typeof event.runId === "string") return event.runId;
  if ("runCode" in event && typeof event.runCode === "string") return event.runCode;
  return "stream";
}


function aguiEventSummary(event: TranscriptAguiEvent) {
  if ("delta" in event && typeof event.delta === "string" && event.delta.trim()) return event.delta;
  if ("content" in event && typeof event.content === "string" && event.content.trim()) return event.content;
  if ("message" in event && typeof event.message === "string" && event.message.trim()) return event.message;
  if ("toolCallName" in event && typeof event.toolCallName === "string") return event.toolCallName;
  if ("metadata" in event && event.metadata && typeof event.metadata === "object") {
    const metadata = event.metadata as Record<string, string>;
    return metadata.summary ?? metadata.skillName ?? ("outcome" in event && typeof event.outcome === "string" ? event.outcome : "event received");
  }
  return "event received";
}

function aguiEventMillis(event: TranscriptAguiEvent) {
  if ("timestamp" in event && typeof event.timestamp === "number") return event.timestamp;
  const parsed = Date.parse(aguiEventTime(event));
  return Number.isNaN(parsed) ? null : parsed;
}

export type ShortTermMemoryRuntimeNoticeKind =
  | "compaction_requested"
  | "compaction_started"
  | "compaction_completed"
  | "compaction_failed"
  | "tool_schema_over_budget";

export interface ShortTermMemoryRuntimeNotice {
  kind: ShortTermMemoryRuntimeNoticeKind;
  timestamp: number;
  estimatedTokens?: number | null;
  limitTokens?: number | null;
  toolCount?: number | null;
}

function shortTermMemoryEventName(event: TranscriptAguiEvent) {
  if ("name" in event && typeof event.name === "string") return event.name;
  if ("eventName" in event && typeof event.eventName === "string") return event.eventName;
  return "";
}

function numberFromUnknown(value: unknown) {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function compactionNoticeKind(event: TranscriptAguiEvent): ShortTermMemoryRuntimeNoticeKind | null {
  switch (shortTermMemoryEventName(event)) {
    case "tron.short_term_memory.context.compaction_requested":
    case "agent.context.compaction_requested":
      return "compaction_requested";
    case "tron.short_term_memory.compaction.started":
    case "agent.compaction.started":
      return "compaction_started";
    case "tron.short_term_memory.compaction.completed":
    case "agent.compaction.completed":
      return "compaction_completed";
    case "tron.short_term_memory.compaction.failed":
    case "agent.compaction.failed":
      return "compaction_failed";
    default:
      return null;
  }
}

function isRunFinishedEvent(event: TranscriptAguiEvent) {
  const type = aguiEventType(event).toUpperCase();
  return type === "RUN_FINISHED" || type === "AGENT.RUN.COMPLETED";
}

function isRunErrorEvent(event: TranscriptAguiEvent) {
  const type = aguiEventType(event).toUpperCase();
  return type === "RUN_ERROR" || type === "AGENT.RUN.FAILED";
}

function toolSchemaBudgetFields(message: string) {
  const matched = message.match(
    /estimatedTokens=(\d+),\s*limitTokens=(\d+),\s*toolCount=(\d+)/i,
  );
  return {
    estimatedTokens: matched ? Number.parseInt(matched[1], 10) : null,
    limitTokens: matched ? Number.parseInt(matched[2], 10) : null,
    toolCount: matched ? Number.parseInt(matched[3], 10) : null,
  };
}

export function latestShortTermMemoryRuntimeNotice(
  events: TranscriptAguiEvent[],
): ShortTermMemoryRuntimeNotice | null {
  let compactionNotice: ShortTermMemoryRuntimeNotice | null = null;
  let toolSchemaNotice: ShortTermMemoryRuntimeNotice | null = null;
  let latestSuccessfulRunAt = Number.NEGATIVE_INFINITY;

  for (let index = 0; index < events.length; index += 1) {
    const event = events[index];
    const timestamp = aguiEventMillis(event) ?? index;
    const kind = compactionNoticeKind(event);
    if (kind) {
      const payload = shortTermMemoryEventPayload(event);
      compactionNotice = {
        kind,
        timestamp,
        estimatedTokens: numberFromUnknown(payload?.compactionInputTokenEstimate)
          ?? numberFromUnknown(payload?.estimatedTokens),
        limitTokens: numberFromUnknown(payload?.maxInputTokens),
      };
    }

    if (isRunFinishedEvent(event)) {
      latestSuccessfulRunAt = Math.max(latestSuccessfulRunAt, timestamp);
      continue;
    }
    if (!isRunErrorEvent(event)) continue;
    const metadata = aguiEventMetadata(event);
    const code = (
      "code" in event && typeof event.code === "string"
        ? event.code
        : metadata?.failureCode ?? ""
    ).toLowerCase();
    const message = aguiEventSummary(event);
    if (code !== "tool_schema_over_budget" && !message.includes("TOOL_SCHEMA_OVER_BUDGET")) {
      continue;
    }
    const fields = toolSchemaBudgetFields(message);
    toolSchemaNotice = {
      kind: "tool_schema_over_budget",
      timestamp,
      ...fields,
    };
  }

  if (toolSchemaNotice && toolSchemaNotice.timestamp < latestSuccessfulRunAt) {
    toolSchemaNotice = null;
  }
  if (!toolSchemaNotice) return compactionNotice;
  if (!compactionNotice) return toolSchemaNotice;
  return toolSchemaNotice.timestamp >= compactionNotice.timestamp
    ? toolSchemaNotice
    : compactionNotice;
}
















function aguiEventStableKey(event: TranscriptAguiEvent) {
  const metadata = "metadata" in event ? event.metadata as Record<string, unknown> | undefined : undefined;
  const tron = metadata?.tron as { eventId?: unknown } | undefined;
  if (typeof tron?.eventId === "string") return `protocol:${tron.eventId}`;
  if ("id" in event && typeof event.id === "string") return `audit:${event.id}`;
  const messageId = "messageId" in event && typeof event.messageId === "string" ? event.messageId : "";
  const toolCallId = "toolCallId" in event && typeof event.toolCallId === "string" ? event.toolCallId : "";
  return [
    aguiEventRunCode(event),
    aguiEventType(event),
    "name" in event ? event.name : "",
    aguiEventTime(event),
    messageId,
    toolCallId,
    aguiEventSummary(event),
    "value" in event ? JSON.stringify(event.value) : "",
  ].join("\u0000");
}

function mergeTranscriptAguiEvents<T extends TranscriptAguiEvent>(...sources: T[][]) {
  const seen = new Set<string>();
  const merged: { event: T; timestamp: number }[] = [];
  for (const source of sources) {
    for (const event of source) {
      const key = aguiEventStableKey(event);
      if (seen.has(key)) continue;
      seen.add(key);
      merged.push({ event, timestamp: aguiEventMillis(event) ?? 0 });
    }
  }
  return merged.sort((left, right) => left.timestamp - right.timestamp).map(({ event }) => event);
}


































function availableChatModels(models: ModelSelectOption[]) {
  // Keep unavailable fixed models in this list. A persisted session selection
  // must remain visible (and disabled) instead of silently falling back.
  // Keep the PersonAI ChatAuto option too: modelsForAgent reads its reasoning
  // efforts for the synthetic automatic route and filters it out of the list.
  return models.filter((model) => model.modelType === "TEXT");
}

interface ChatModelOption {
  accessPlatform: string | null;
  cacheHitCoefficient: number | null;
  contextWindowTokens: number | null;
  defaultReasoningEffort: ReasoningEffort | null;
  displayName: string;
  enabled: boolean;
  inputCoefficient: number | null;
  isDefault: boolean;
  modelCode: string | null;
  modelName: string;
  modelSelection: ModelSelection | null;
  optionCode: string;
  providerCode: string | null;
  remoteStatus: string | null;
  qualityType: "High" | "Middle" | "Low" | null;
  source: "internal-agent" | "system-agent";
  supportedReasoningEfforts: ReasoningEffort[];
  upstreamVendorName: string | null;
  outputCoefficient: number | null;
  vendor: string | null;
}

interface QueryStatus {
  loading?: boolean;
  error?: Error | null;
  retry?: () => void;
}

function BackgroundCommandLog({ sessionCode, taskId, terminalId, commandText, visible }: { sessionCode: string; taskId: string; terminalId: string; commandText?: string; visible: boolean }) {
  const [output, setOutput] = useState("");
  const cursorsRef = useRef({ stdout: 0, stderr: 0 });
  const taskKeyRef = useRef("");
  const [done, setDone] = useState(false);
  const [exitCode, setExitCode] = useState<number | null>(null);
  const [copied, setCopied] = useState(false);
  const [cachedCommandText, setCachedCommandText] = useState(commandText ?? "");
  const outputRef = useRef<HTMLPreElement>(null);
  const followRef = useRef(true);
  useEffect(() => {
    if (commandText) setCachedCommandText(commandText);
  }, [commandText]);
  useEffect(() => {
    const taskKey = `${sessionCode}:${taskId}:${terminalId}`;
    if (taskKeyRef.current !== taskKey) {
      taskKeyRef.current = taskKey;
      cursorsRef.current = { stdout: 0, stderr: 0 };
      followRef.current = true;
      setOutput("");
      setDone(false);
      setExitCode(null);
      setCopied(false);
      setCachedCommandText(commandText ?? "");
    }
    if (!taskId || !visible) return;
    let cancelled = false;
    let timer: number | undefined;
    const poll = async () => {
      try {
        const cursors = cursorsRef.current;
        const result = await requestApi<any>(`/api/v1/chats/sessions/${encodeURIComponent(sessionCode)}/commands/${encodeURIComponent(taskId)}/output?stdoutCursor=${cursors.stdout}&stderrCursor=${cursors.stderr}`);
        if (cancelled) return;
        const next = `${result.stdout?.content ?? ""}${result.stderr?.content ? `\n${result.stderr.content}` : ""}`;
        if (next) {
          setOutput((current) => current + next);
          requestAnimationFrame(() => { if (followRef.current && outputRef.current) outputRef.current.scrollTop = outputRef.current.scrollHeight; });
        }
        cursorsRef.current = { stdout: result.stdout?.nextCursor ?? cursors.stdout, stderr: result.stderr?.nextCursor ?? cursors.stderr };
        const terminal = ["completed", "cancelled", "timed_out", "failed"].includes(result.status);
        if (result.exitCode != null) setExitCode(result.exitCode);
        setDone(terminal);
        if (!terminal) timer = window.setTimeout(poll, 1000);
      } catch { if (!cancelled) timer = window.setTimeout(poll, 2000); }
    };
    void poll();
    return () => { cancelled = true; if (timer !== undefined) window.clearTimeout(timer); };
  }, [sessionCode, taskId, terminalId, visible]);
  if (terminalId) return <AgentTerminalTab sessionCode={sessionCode} terminalId={terminalId} visible={visible} compact />;
  const displayCommandText = commandText || cachedCommandText;
  const handleCopy = () => {
    if (!displayCommandText) return;
    void navigator.clipboard.writeText(displayCommandText);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };
  return (
    <section className="flex h-full min-h-0 flex-col">
      <header className="flex flex-col gap-2 border-b border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)]/50 px-3.5 py-2.5">
        {displayCommandText ? (
          <div className="flex items-start gap-1.5 font-mono text-xs text-[var(--color-on-surface)]">
            <span className="select-none text-[var(--color-on-surface-variant)]">$</span>
            <span className="min-w-0 flex-1 whitespace-pre-wrap break-all leading-relaxed">{displayCommandText}</span>
          </div>
        ) : null}
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--color-on-surface-variant)]">
            <span className={cn("size-1.5 rounded-full", done ? (exitCode === 0 || exitCode == null ? "bg-[var(--color-outline)]" : "bg-[var(--color-error)]") : "animate-pulse bg-emerald-500")} aria-hidden="true" />
            {done ? `已结束${exitCode == null ? "" : ` · 退出码 ${exitCode}`}` : "运行中"}
          </span>
          <button
            type="button"
            onClick={handleCopy}
            className="inline-flex h-6 items-center gap-1 rounded px-2 text-[11px] font-medium text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]"
          >
            {copied ? "已复制" : "复制"}
          </button>
        </div>
      </header>
      <AnsiCommandOutput text={output} outputRef={outputRef} done={done} onScroll={(element) => { followRef.current = element.scrollHeight - element.scrollTop - element.clientHeight < 24; }} />
    </section>
  );
}

function AnsiCommandOutput({ text, outputRef, done, onScroll }: { text: string; outputRef: React.RefObject<HTMLPreElement | null>; done: boolean; onScroll: (element: HTMLPreElement) => void }) {
  const html = useMemo(() => {
    const escaped = text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    return escaped.replace(/\u001b\[([0-9;]*)m/g, (_match, codes: string) => {
      if (!codes || codes === "0") return "</span>";
      const colors: Record<string, string> = { "30":"#111827", "31":"#ef4444", "32":"#22c55e", "33":"#eab308", "34":"#3b82f6", "35":"#d946ef", "36":"#06b6d4", "37":"#e5e7eb", "90":"#6b7280", "91":"#f87171", "92":"#4ade80", "93":"#fde047", "94":"#60a5fa", "95":"#e879f9", "96":"#22d3ee", "97":"#fff" };
      const code = codes.split(";").at(-1) ?? "";
      return colors[code] ? `<span style="color:${colors[code]}">` : "";
    });
  }, [text]);
  return (
    <pre
      ref={outputRef}
      onScroll={(event) => onScroll(event.currentTarget)}
      className="min-h-0 flex-1 overflow-auto whitespace-pre-wrap break-words px-3.5 py-3 font-mono text-xs leading-relaxed text-[var(--color-on-surface)]"
      dangerouslySetInnerHTML={{ __html: html || (done ? "" : `<span class="text-[var(--color-on-surface-variant)]">Waiting for output…</span>`) }}
    />
  );
}

interface ChatRightPanelSnapshot {
  compactionBusy: boolean;
  contextEvents: TranscriptAguiEvent[];
  goal?: ChatSessionGoalView | null;
  goalBusy: boolean;
  goalStatus: QueryStatus;
  latestCompaction?: ChatSessionCompaction | null;
  latestCompactionStatus: QueryStatus;
  latestRequestEstimate?: ChatTokenEstimateSnapshot | null;
  latestUsageAudit?: ChatUsageAuditSnapshot | null;
  messages: ChatMessage[];
  model?: ChatModelOption | null;
  /** A run of this session is active; its steps commit while it runs. */
  running: boolean;
  selectedModel?: ChatModelOption | null;
  session: ChatSession;
  workspaceGoalRunning: boolean;
}

interface ChatAgentOption {
  agentCode: string;
  baseAgentCode?: string | null;
  description: string;
  modelCacheState?: SystemAgentModelCacheState;
  models: SystemAgentModelRecord[];
  name: string;
  kind: "internal" | "system";
}

const mainChatAgentOption: ChatAgentOption = {
  agentCode: "main-agent",
  description: "Platform main in-process agent runtime.",
  models: [],
  name: "Main Agent",
  kind: "internal",
};

function availableChatAgents(internalRecords: WorkspaceInternalAgentRecord[], systemRecords: WorkspaceSystemAgentRecord[]) {
  const internalAgents: ChatAgentOption[] = internalRecords.filter((record) => record.enabled !== false).map((record) => ({
    agentCode: record.agentCode,
    description: record.description,
    models: [] as SystemAgentModelRecord[],
    name: record.name,
    kind: "internal" as const,
  }));
  const systemAgents = systemRecords
    .filter((record) => record.available && record.enabled)
    .map((record) => ({
      agentCode: record.agentCode,
      baseAgentCode: record.baseAgentCode ?? null,
      description: record.description,
      modelCacheState: record.modelCacheState ?? "MISSING",
      models: record.models,
      name: record.name,
      kind: "system" as const,
    }));
  return [...internalAgents, ...systemAgents];
}

function isMainChatAgent(agentCode: string) {
  return agentCode.trim().toLowerCase() === mainChatAgentOption.agentCode;
}

function normalizeModelSelection(model: ModelSelectOption): ModelSelection {
  return model.modelSelection ?? {
    kind: "Fixed",
    providerCode: null,
    modelCode: model.modelCode,
    qualityType: null,
    routeCode: null,
  };
}

function modelsForAgent(
  models: ModelSelectOption[],
  selectedAgent: ChatAgentOption | null,
  automaticModelLabel: string,
  autoChatReady: boolean,
): ChatModelOption[] {
  if (!selectedAgent || selectedAgent.kind === "internal") {
    const autoSource = models.find((model) => model.modelSelection?.kind === "ProviderRoute"
      && model.modelSelection.routeCode === "ChatAuto") ?? null;
    const fixedModels = models
      .filter((model) => model !== autoSource)
      .map((model) => ({
      accessPlatform: model.accessPlatform ?? null,
      cacheHitCoefficient: model.cacheHitCoefficient ?? null,
      contextWindowTokens: model.contextWindowTokens ?? null,
      defaultReasoningEffort: model.defaultReasoningEffort ?? null,
      displayName: model.displayName,
      enabled: model.enabled,
      inputCoefficient: model.inputCoefficient ?? null,
      isDefault: Boolean(model.isDefault),
      modelCode: model.modelCode,
      modelName: model.modelName,
      modelSelection: normalizeModelSelection(model),
      optionCode: model.optionCode ?? `main:${model.modelCode}`,
      providerCode: model.providerCode ?? null,
      remoteStatus: model.remoteStatus ?? null,
      qualityType: model.qualityType ?? model.modelSelection?.qualityType ?? null,
      source: "internal-agent" as const,
      supportedReasoningEfforts: model.supportedReasoningEfforts ?? [],
      upstreamVendorName: model.upstreamVendorName ?? null,
      outputCoefficient: model.outputCoefficient ?? null,
      vendor: model.vendor ?? null,
    }));
    const hasEnabledFixed = fixedModels.some((model) => model.enabled);
    const includeAuto = autoChatReady && (hasEnabledFixed || Boolean(autoSource?.enabled));
    return includeAuto
      ? [autoChatModelOption(
        selectedAgent?.agentCode ?? mainChatAgentOption.agentCode,
        automaticModelLabel,
        autoSource,
      ), ...fixedModels]
      : fixedModels;
  }

  return selectedAgent.models
    .map((model) => {
      const presentation = systemAgentModelPresentation(model);
      return {
        accessPlatform: presentation.accessPlatform,
        cacheHitCoefficient: null,
        contextWindowTokens: model.contextWindowTokens ?? null,
        defaultReasoningEffort: null,
        displayName: presentation.displayName,
        enabled: true,
        inputCoefficient: null,
        isDefault: false,
        modelCode: null,
        modelName: model.modelId,
        modelSelection: null,
        optionCode: `system:${selectedAgent.agentCode}:${model.modelId}`,
        providerCode: null,
        remoteStatus: null,
        qualityType: null,
        source: "system-agent" as const,
        supportedReasoningEfforts: model.supportedReasoningEfforts ?? [],
        upstreamVendorName: null,
        outputCoefficient: null,
        vendor: presentation.accessPlatform,
      };
    })
    .sort((left, right) => (
      (left.accessPlatform ?? "").localeCompare(right.accessPlatform ?? "")
      || left.displayName.localeCompare(right.displayName)
      || left.modelName.localeCompare(right.modelName)
    ));
}

function autoChatModelOption(
  agentCode: string,
  displayName: string,
  source: ModelSelectOption | null,
): ChatModelOption {
  return {
    accessPlatform: null,
    cacheHitCoefficient: null,
    contextWindowTokens: null,
    defaultReasoningEffort: source?.defaultReasoningEffort ?? null,
    displayName,
    enabled: true,
    inputCoefficient: null,
    isDefault: true,
    modelCode: null,
    modelName: "",
    modelSelection: {
      kind: "Auto",
      providerCode: null,
      modelCode: null,
      qualityType: null,
      routeCode: null,
    },
    optionCode: `auto:${agentCode}`,
    providerCode: null,
    remoteStatus: null,
    qualityType: null,
    source: "internal-agent",
    supportedReasoningEfforts: source?.supportedReasoningEfforts ?? [],
    upstreamVendorName: null,
    outputCoefficient: null,
    vendor: null,
  };
}

export function defaultChatModelOption<
  TOption extends {
    enabled: boolean;
    isDefault: boolean;
    modelSelection: ModelSelection | null;
    source: ChatModelOption["source"];
  },
>(options: TOption[]) {
  if (!options.length) return null;
  if (options[0].source === "system-agent") return options[0];
  const enabled = options.filter((option) => option.enabled);
  return enabled.find((option) => option.modelSelection?.kind === "Auto")
    ?? enabled.find((option) => option.modelSelection?.kind === "ProviderRoute"
    && option.modelSelection.routeCode === "ChatAuto")
    ?? enabled.find((option) => option.isDefault)
    ?? enabled[0]
    ?? options[0];
}

function iconButtonClass(active = false) {
  return cn(
    "inline-flex size-8 flex-none items-center justify-center rounded-md border border-transparent text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] disabled:pointer-events-none disabled:opacity-50",
    active && "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]",
  );
}

function smallActionButtonClass() {
  return "inline-flex min-h-8 items-center rounded-md border border-[var(--color-outline-variant)] px-2.5 text-xs font-medium text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] disabled:pointer-events-none disabled:opacity-50";
}

function QueryStatusLine({
  errorText,
  loadingText,
  retryText,
  status,
}: {
  errorText: string;
  loadingText: string;
  retryText: string;
  status?: QueryStatus;
}) {
  if (status?.loading) {
    return (
      <p className="inline-flex items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]">
        <LoaderCircle className="animate-spin" size={13} />
        <ShinyText>{loadingText}</ShinyText>
      </p>
    );
  }
  if (status?.error) {
    return (
      <div className="space-y-2 text-xs text-[var(--color-error)]">
        <div className="flex items-start gap-1.5">
          <CircleAlert className="mt-0.5 shrink-0" size={13} />
          <span>{errorText}</span>
        </div>
        {status.retry ? (
          <button className={smallActionButtonClass()} type="button" onClick={status.retry}>

            <span className="ml-1.5">{retryText}</span>
          </button>
        ) : null}
      </div>
    );
  }
  return null;
}



type BadgeToneName = "secondary" | "info" | "success" | "warning" | "error";

interface ContextMemoryBlockItem {
  placement?: ContextBlockPlacement | "protocol";
  code: string;
  colorIndex: number;
  detailCode?: ContextDetailBlock;
  detailValue?: unknown;
  snapshotSequence?: string;
  order: number;
  sources?: { id: string; name: string }[];
  limitDescription?: string;
  configuredTokens?: number | null;
  lentTokens?: number;
  borrowedTokens?: number;
  unallocatedTokens?: number;
  limitTokens: number | null;
  name: string;
  description?: string;
  updateMode?: ContextBlockUpdateMode;
  tokens: number;
}



export function buildReportedContextMemoryBlocks(
  snapshot: ContextAssemblySnapshot,
  translate: (key: string, options?: Record<string, unknown>) => string,
  catalog?: ContextBlockCatalog,
): ContextMemoryBlockItem[] {
  const prefix = "chat.shortTermMemory.contextPanel.";
  const borrowing = contextBudgetBorrowing(snapshot.blocks);
  const placements = contextBlockPlacements(snapshot.blocks, "framework.history");
  const label = (id: string) => catalog?.get(id)?.displayName || contextBlockName(id, translate);
  const detailAliases: Record<string, ContextDetailBlock> = {
    "framework.instructions": "systemPrompt", seed_prompt_prefix: "systemPrompt",
    application_context: "applicationContext", execution_context: "applicationContext", "framework.history": "history",
  };
  const blocks: ContextMemoryBlockItem[] = [...snapshot.blocks].sort((left,right) => left.position-right.position).map((block, index) => ({
    code: block.id,
    placement: placements.get(block.id),
    colorIndex: index,
    detailCode: snapshot.snapshotSequence ? detailAliases[block.id] ?? block.id : undefined,
    snapshotSequence: snapshot.snapshotSequence,
    order: index + 1,
    sources: block.sources.length > 1 || block.sources.some((id) => id !== block.id)
      ? block.sources.map((id) => ({ id, name: id === "framework.instructions" ? translate(prefix + "baseInstructionsName") : label(id) })) : undefined,
    configuredTokens: block.configuredTokens,
    lentTokens: borrowing.lentByBlock.get(block.id) ?? 0,
    borrowedTokens: block.id === "framework.history" ? borrowing.borrowedTokens : 0,
    unallocatedTokens: block.id === "framework.history" ? borrowing.unallocatedTokens : 0,
    limitTokens: block.configuredTokens,
    name: label(block.id),
    description: catalog?.get(block.id)?.description,
    updateMode: catalog?.get(block.id)?.updateMode,
    tokens: block.finalTokens,
    limitDescription: block.reason || (block.originalTokens !== null && block.originalTokens > block.finalTokens
      ? translate(prefix + "reductionStat", { original: formatCompactTokenCount(block.originalTokens), final: formatCompactTokenCount(block.finalTokens) }) : undefined),
  }));
  const protocolLimit = snapshot.budgetBreakdown?.toolSchemaBudgetTokens;
  if (snapshot.protocolTokens !== null) blocks.push({
    code: "protocol",
    placement: "protocol",
    order: blocks.length + 1,
    colorIndex: blocks.length,
    detailCode: snapshot.toolsDetail !== undefined || snapshot.snapshotSequence ? "toolSchema" : undefined,
    detailValue: snapshot.toolsDetail,
    snapshotSequence: snapshot.snapshotSequence,
    name: label("protocol") === "protocol" ? translate(prefix + "protocolName") : label("protocol"),
    description: catalog?.get("protocol")?.description,
    updateMode: catalog?.get("protocol")?.updateMode,
    limitTokens: typeof protocolLimit === "number" && Number.isSafeInteger(protocolLimit) && protocolLimit >= 0
      ? protocolLimit : null,
    tokens: snapshot.protocolTokens,
    limitDescription: translate(prefix + "protocolNote"),
  });
  return blocks;
}

// 主题图表色循环取色：同一份装配报告里相邻的记忆块必定不同色，明细行沿用同一取色结果。
const contextBlockChartColors = [
  "bg-[var(--color-chart-1)]",
  "bg-[var(--color-chart-2)]",
  "bg-[var(--color-chart-3)]",
  "bg-[var(--color-chart-4)]",
  "bg-[var(--color-chart-5)]",
];

function contextBlockColorClass(colorIndex: number) {
  return contextBlockChartColors[Math.abs(Math.trunc(colorIndex)) % contextBlockChartColors.length];
}

function ContextOverviewPanel({
  breakdown,
  compactionBusy,

  snapshot,
  modelLabel,
  onCreateCompaction,
  session,
}: {
  breakdown: ChatContextBudgetBreakdown | null;
  compactionBusy?: boolean;
  snapshot: ContextAssemblySnapshot | null;
  modelLabel: string;
  onCreateCompaction?: () => void;
  session?: ChatSession;
}) {
  const { t } = useTranslation("pages");
  const usedTokens = snapshot?.estimatedInputTokens ?? null;
  const inputBudget = snapshot?.inputCapacity ?? null;
  const windowLimit = breakdown?.contextWindowLimit ?? null;
  const percent = usedTokens !== null && inputBudget !== null && inputBudget > 0
    ? contextPercent(usedTokens, inputBudget) : null;
  const statusLabel = contextStatusLabel(null, breakdown, (key) => t(key));
  const statusTone = contextStatusTone(null, breakdown);

  return (
    <div className="min-w-0 space-y-3">
      <div className="flex min-w-0 items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-1">
            <h3 className="text-xs font-semibold uppercase text-[var(--color-on-surface)]">
              {t("chat.shortTermMemory.contextPanel.shortTermMemory")}
            </h3>
            <InfoTooltip ariaLabel={t("chat.shortTermMemory.contextPanel.budgetFormulaAria")} align="start">
              <p className="max-w-[18rem] whitespace-normal leading-5">{t("chat.shortTermMemory.contextPanel.savedReportHelp")}</p>
            </InfoTooltip>
          </div>
          <p className="truncate text-[11px] text-[var(--color-on-surface-variant)]" title={modelLabel} data-testid="context-model-label">
            {modelLabel}
            {windowLimit ? ` · ${formatCompactTokenCount(windowLimit)} ${t("chat.shortTermMemory.contextPanel.windowSuffix")}` : ""}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {snapshot && statusLabel ? <Badge className="h-5 rounded px-1.5 text-[11px]" variant={statusTone}>
            {statusLabel}
          </Badge> : null}
          <Button
            aria-label={t(compactionBusy ? "chat.shortTermMemory.compactingMemory" : "chat.shortTermMemory.compactMemory")}
            aria-busy={compactionBusy || undefined}
            disabled={!session || !onCreateCompaction || compactionBusy}
            size="icon-sm"
            title={t("chat.shortTermMemory.compactMemory")}
            type="button"
            variant="ghost"
            onClick={onCreateCompaction}
          >
            {compactionBusy ? <LoaderCircle aria-hidden="true" className="animate-spin" /> : <FileArchive aria-hidden="true" />}
          </Button>
        </div>
      </div>
      <div className="flex min-w-0 items-baseline justify-between gap-3">
        <div className="min-w-0 truncate text-2xl font-bold text-[var(--color-on-surface)]">
          {formatCompactTokenCount(usedTokens)}
          <span className="px-1">/</span>
          {formatCompactTokenCount(inputBudget)}
        </div>
        <div className="shrink-0 text-sm font-medium text-[var(--color-on-surface-variant)]">
          {formatPercent(percent)}
        </div>
      </div>
      {percent !== null ? <div className="h-2.5 overflow-hidden rounded-full bg-[var(--color-surface-container-high)]">
        <div
          className={cn(
            "h-full rounded-full transition-[width]",
            statusTone === "error" ? "bg-[var(--color-error)]" : statusTone === "warning" ? "bg-[var(--color-warning)]" : "bg-[var(--color-success)]",
          )}
          style={{ width: `${percent}%` }}
        />
      </div> : null}
    </div>
  );
}

function ContextRuntimeNoticePanel({ notice }: { notice: ShortTermMemoryRuntimeNotice }) {
  const { t } = useTranslation("pages");
  const pending = notice.kind === "compaction_requested" || notice.kind === "compaction_started";
  const success = notice.kind === "compaction_completed";
  const title = t(`chat.shortTermMemory.contextPanel.runtimeNotices.${notice.kind}.title`);
  const detail = notice.kind === "tool_schema_over_budget"
    && notice.estimatedTokens != null
    && notice.limitTokens != null
    ? t("chat.shortTermMemory.contextPanel.runtimeNotices.tool_schema_over_budget.detailWithBudget", {
      actual: formatCompactTokenCount(notice.estimatedTokens),
      limit: formatCompactTokenCount(notice.limitTokens),
      count: notice.toolCount ?? "-",
    })
    : t(`chat.shortTermMemory.contextPanel.runtimeNotices.${notice.kind}.detail`);

  return (
    <section
      aria-live="polite"
      className={cn(
        "flex items-start gap-2.5 rounded-md border px-3 py-2.5 text-xs",
        pending && "border-[var(--color-outline-variant)] bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]",
        success && "border-[var(--color-success)]/30 bg-[var(--color-success-container)] text-[var(--color-on-success-container)]",
        !pending && !success && "border-[var(--color-error)]/30 bg-[var(--color-error-container)] text-[var(--color-on-error-container)]",
      )}
      data-notice-kind={notice.kind}
      data-testid="context-runtime-notice"
      role={!pending && !success ? "alert" : "status"}
    >
      {pending ? (
        <LoaderCircle className="mt-0.5 shrink-0 animate-spin" size={14} />
      ) : success ? (
        <CheckCircle2 className="mt-0.5 shrink-0" size={14} />
      ) : (
        <CircleAlert className="mt-0.5 shrink-0" size={14} />
      )}
      <div className="min-w-0 space-y-0.5">
        <div className="font-medium">{title}</div>
        <div className="break-words opacity-80">{detail}</div>
      </div>
    </section>
  );
}

function ContextStat({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0 rounded-md bg-[var(--color-surface-container)] px-2 py-1.5">
      <div className="truncate text-sm font-semibold text-[var(--color-on-surface)]">{value}</div>
      <div className="truncate text-[10px] text-[var(--color-on-surface-variant)]">{label}</div>
    </div>
  );
}

function ContextStructurePanel({
  sessionCode,
  blocks,
  assistantCode,
}: {
  sessionCode: string;
  blocks: ContextMemoryBlockItem[];
  assistantCode?: string;
}) {
  return (
    <div>
      {blocks.map((block) => (
        <ContextMemoryBlockRow key={block.code} block={block} assistantCode={assistantCode} sessionCode={sessionCode} />
      ))}
    </div>
  );
}

function ContextMemoryBlockRow({ block, assistantCode, sessionCode }: { block: ContextMemoryBlockItem; assistantCode?: string; sessionCode: string }) {
  const { t } = useTranslation("pages");
  const navigate = useNavigate();
  const [dialogOpen, setDialogOpen] = useState(false);
  const [detail, setDetail] = useState<unknown>(null);
  const [detailViewMode, setDetailViewMode] = useState<"preview" | "raw">("preview");
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState(false);
  const fillClass = contextBlockColorClass(block.colorIndex);
  const percent = contextPercent(block.tokens, block.limitTokens);
  const hasCapacity = block.limitTokens != null && block.limitTokens > 0;
  const lentTokens = block.lentTokens ?? 0;
  const borrowedTokens = block.borrowedTokens ?? 0;
  const unallocatedTokens = block.unallocatedTokens ?? 0;
  const budgetTitle = lentTokens > 0
    ? t("chat.shortTermMemory.contextPanel.lentBudget", { used: block.tokens, configured: block.configuredTokens, lent: lentTokens })
    : borrowedTokens > 0
      ? t("chat.shortTermMemory.contextPanel.borrowedBudget", { used: block.tokens, configured: block.configuredTokens, borrowed: borrowedTokens, unallocated: unallocatedTokens })
      : block.limitTokens == null ? String(block.tokens) : `${block.tokens} / ${block.limitTokens}`;
  useEffect(() => {
    if (!dialogOpen || !block.detailCode) return;
    if (block.detailValue !== undefined) {
      setDetail(block.detailValue);
      setLoading(false);
      setLoadError(false);
      return;
    }
    const controller = new AbortController();
    setLoading(true);
    setLoadError(false);
    setDetail(null);
    let refreshing = true;
    void requestApi<unknown>(chatApiEndpoints.getChatContextDetail, {
      queryParams: { sessionCode, blockCode: block.detailCode, ...(block.snapshotSequence ? { snapshotSequence: block.snapshotSequence } : {}) },
      headers: assistantCode ? { "X-Assistant-Code": assistantCode } : undefined,
      signal: controller.signal,
    }).then((value) => { if (!controller.signal.aborted) setDetail(value); }).catch(() => {
      if (!controller.signal.aborted) setLoadError(true);
    }).finally(() => {
      refreshing = false;
      if (!controller.signal.aborted) setLoading(false);
    });
    const timer = block.detailCode === "applicationContext" && !block.snapshotSequence ? window.setInterval(() => {
      if (refreshing) return;
      refreshing = true;
      void requestApi<unknown>(chatApiEndpoints.getChatContextDetail, {
        queryParams: { sessionCode, blockCode: block.detailCode }, headers: assistantCode ? { "X-Assistant-Code": assistantCode } : undefined, signal: controller.signal,
      }).then((value) => { if (!controller.signal.aborted) { setDetail(value); setLoadError(false); } }).catch(() => {
        if (!controller.signal.aborted) setLoadError(true);
      }).finally(() => { refreshing = false; });
    }, 3000) : undefined;
    return () => { controller.abort(); if (timer !== undefined) window.clearInterval(timer); };
  }, [block.detailCode, block.detailValue, block.snapshotSequence, dialogOpen, assistantCode, sessionCode]);
  let parsedDetail = detail;
  if (typeof detail === "string") {
    try {
      parsedDetail = JSON.parse(detail) as unknown;
    } catch {
      parsedDetail = detail;
    }
  }
  const rawValue = block.detailCode ? contextDetailRawValue(block.detailCode, parsedDetail) : parsedDetail;
  const rawDetail = detail == null
    ? ""
    : typeof rawValue === "string" ? rawValue : JSON.stringify(rawValue, null, 2) ?? String(rawValue);
  const contents = (
    <>
      <div className="flex min-w-0 items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-1">
          <button type="button" disabled={!block.detailCode} onClick={() => setDialogOpen(true)} title={block.code === "protocol" ? undefined : block.limitDescription} className="group flex min-w-0 flex-wrap items-baseline gap-1 rounded text-left outline-none enabled:cursor-pointer focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)]">
            {block.order ? <span className="shrink-0 font-mono text-[10px] text-[var(--color-on-surface-variant)]">{block.order}.</span> : null}
            <span className="min-w-0 break-words text-xs font-semibold text-[var(--color-on-surface)] transition-colors group-hover:text-[var(--color-primary)]" title={block.code === "protocol" ? undefined : block.code}>{block.name}</span>
          </button>
          <ContextBlockHelp name={block.name} description={block.description} updateMode={block.updateMode}>
            {block.sources?.length ? <div>
                <p className="mb-1">{t("chat.shortTermMemory.contextPanel.mergedSourcesNote")}</p>
                <ol className="space-y-1">
                  {block.sources.map((source, index) => <li className="break-words" key={`${source.id}:${index}`}>
                    <span className="mr-1 font-mono">{block.order}.{index + 1}</span>{source.name}
                  </li>)}
                </ol>
              </div> : null}
          </ContextBlockHelp>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {borrowedTokens > 0 ? <Badge size="sm" variant="info" title={budgetTitle}>{t("chat.shortTermMemory.contextPanel.borrowing")}</Badge> : null}
          <span className="font-mono text-[11px]" data-testid={`context-budget-${block.code}`} title={budgetTitle}>
            {lentTokens > 0 ? <>
              ({formatCompactTokenCount(block.tokens)} + <span className="text-[var(--color-primary)]">{formatCompactTokenCount(lentTokens)}</span>) / {formatCompactTokenCount(block.limitTokens)}
            </> : block.limitTokens == null ? formatCompactTokenCount(block.tokens) : formatTokenLimit(block.tokens, block.limitTokens)}
          </span>
        </div>
      </div>
      {hasCapacity ? <div className="relative mt-1.5 h-1.5 overflow-hidden rounded-full bg-[var(--color-surface-container-high)]" role="progressbar" aria-label={block.name} aria-valuetext={budgetTitle} aria-valuenow={Math.min(block.tokens + lentTokens, block.limitTokens!)} aria-valuemin={0} aria-valuemax={block.limitTokens!} title={budgetTitle}>
        <div className={cn("absolute inset-y-0 left-0", fillClass)} style={{ width: `${percent}%` }} />
        {lentTokens > 0 ? <div className="absolute inset-y-0 bg-[var(--color-primary)] opacity-50" data-testid={`context-lent-${block.code}`} style={{ left: `${percent}%`, width: `${contextPercent(lentTokens, block.limitTokens)}%` }} /> : null}
      </div> : null}
    </>
  );
  return (
    <div className="py-2 first:pt-0 last:pb-0">
      {contents}
      <Dialog open={dialogOpen} onOpenChange={(open) => {
        setDialogOpen(open);
        if (open) setDetailViewMode("preview");
      }}>
        <DialogContent closeLabel={t("chat.applications.closePreview")} className="grid max-h-[80vh] sm:max-w-2xl grid-rows-[auto_minmax(0,1fr)] gap-3 overflow-hidden">
          <div className="flex min-w-0 items-center justify-between gap-3 pr-8">
            <h2 className="truncate text-sm font-semibold text-[var(--color-on-surface)]">{block.name}</h2>
            {detail != null ? (
              <div className="flex shrink-0 items-center gap-1">
                <CopyValueButton
                  ariaLabel={t("chat.shortTermMemory.contextPanel.copyRawJson")}
                  title={t("chat.shortTermMemory.contextPanel.copyRawJson")}
                  value={rawDetail}
                />
                <div className="flex items-center rounded-md bg-[var(--color-surface-container-low)] p-0.5">
                <button
                  aria-pressed={detailViewMode === "preview"}
                  className={cn("rounded px-2 py-1 text-xs transition-colors", detailViewMode === "preview" ? "bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)] shadow-sm" : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]")}
                  type="button"
                  onClick={() => setDetailViewMode("preview")}
                >
                  {t("chat.shortTermMemory.contextPanel.detailViewTree")}
                </button>
                <button
                  aria-pressed={detailViewMode === "raw"}
                  className={cn("rounded px-2 py-1 text-xs transition-colors", detailViewMode === "raw" ? "bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)] shadow-sm" : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]")}
                  type="button"
                  onClick={() => setDetailViewMode("raw")}
                >
                  {t("chat.shortTermMemory.contextPanel.detailViewRaw")}
                </button>
                </div>
              </div>
            ) : null}
          </div>
          <div className="min-h-0 overflow-auto rounded-md bg-[var(--color-surface-container-lowest)] p-3">
            {block.detailCode === "systemPrompt" && block.limitDescription ? <p className="mb-3 text-xs text-[var(--color-on-surface-variant)]">{block.limitDescription}</p> : null}
            {block.detailCode === "applicationContext" ? <p className="mb-3 text-xs text-[var(--color-on-surface-variant)]">{t("chat.applications.snapshotNote")}</p> : null}
            {loading ? <p className="text-sm text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.contextPanel.detailLoading")}</p>
              : loadError ? <p className="text-sm text-[var(--color-error)]">{t("chat.shortTermMemory.contextPanel.detailFailed")}</p>
                : detailViewMode === "preview" && block.detailCode
                  ? <ContextDetailPreview block={block.detailCode} value={parsedDetail} onOpenPrompt={(promptCode) => {
                      const promptPath = `/settings/prompts/detail?${new URLSearchParams({ promptCode }).toString()}`;
                      const tabId = useTabStore.getState().addTab({ title: t("chat.shortTermMemory.contextPanel.detailPromptManagement"), path: promptPath, closable: true, activeNav: `prompt-detail:${promptCode}` });
                      useTabStore.getState().updateTab(tabId, { path: promptPath });
                      setDialogOpen(false);
                      navigate(promptPath);
                    }} />
                  : <pre className="whitespace-pre-wrap break-all font-mono text-xs leading-5 text-[var(--color-on-surface)]">{rawDetail}</pre>}
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ProviderUsagePanel({
  events,
  fallbackSessionUsage,
  usageAudit,
  historyUsage,
}: {
  events: TranscriptAguiEvent[];
  fallbackSessionUsage: { input: number | null; output: number | null; total: number | null };
  usageAudit: ChatUsageAuditSnapshot | null;
  /** Committed step totals of `usage-summary`; null while unavailable, which leaves live events as the only source. */
  historyUsage: ChatUsageSummaryView | null;
}) {
  const { t } = useTranslation("pages");
  // Session totals are the committed steps. Live audit events only stand in
  // while nothing is committed yet: adding them would count committed steps twice.
  const liveSessionUsage = useMemo(() => sessionProviderUsageFromEvents(events), [events]);
  const sessionUsage = useMemo(
    () => (historyUsage ? historyUsage.usage ?? liveSessionUsage : liveSessionUsage),
    [historyUsage, liveSessionUsage],
  );
  // The current run's audit is the live value; a reloaded session shows its latest committed attempt.
  const providerUsage = usageAudit?.providerUsage ?? historyUsage?.latestUsage ?? null;
  const sessionInput = sessionUsage?.inputTokens ?? fallbackSessionUsage.input;
  const sessionOutput = sessionUsage?.outputTokens ?? fallbackSessionUsage.output;

  return (
    <section className="space-y-3 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-lowest)] p-3">
      <div>
        <h3 className="text-xs font-semibold uppercase text-[var(--color-on-surface-variant)]">
          {t("chat.shortTermMemory.contextSections.providerUsage")}
        </h3>
      </div>
      <div>
        <h4 className="mb-1.5 text-[11px] font-medium text-[var(--color-on-surface-variant)]">
          {t("chat.shortTermMemory.contextPanel.currentSessionUsage")}
        </h4>
        <div className="grid grid-cols-4 gap-1.5">
          <ContextStat label={t("chat.shortTermMemory.contextPanel.input")} value={formatCompactTokenCount(sessionInput)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.cached")} value={formatCompactTokenCount(sessionUsage?.cachedInputTokens ?? 0)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.reasoning")} value={formatCompactTokenCount(sessionUsage?.reasoningTokens)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.output")} value={formatCompactTokenCount(sessionOutput)} />
        </div>
      </div>
      <div>
        <h4 className="mb-1.5 text-[11px] font-medium text-[var(--color-on-surface-variant)]">
          {t("chat.shortTermMemory.contextPanel.latestRequestUsage")}
        </h4>
        <div className="grid grid-cols-4 gap-1.5">
          <ContextStat label={t("chat.shortTermMemory.contextPanel.input")} value={formatCompactTokenCount(providerUsage?.inputTokens)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.cached")} value={formatCompactTokenCount(providerUsage?.cachedInputTokens)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.reasoning")} value={formatCompactTokenCount(providerUsage?.reasoningTokens)} />
          <ContextStat label={t("chat.shortTermMemory.contextPanel.output")} value={formatCompactTokenCount(providerUsage?.outputTokens)} />
        </div>
      </div>
    </section>
  );
}

export function RightContextSidebar({
  assistantCode,
  refreshInterval,
  running,
  events,
  latestCompactionStatus,
  latestUsageAudit,
  messages,
  onCreateCompaction,
  compactionBusy,
  session,
}: {
  assistantCode?: string;
  refreshInterval?: number;
  /** A run of this session is active: the committed totals are polled and read once more when it ends. */
  running?: boolean;
  events: TranscriptAguiEvent[];
  goal?: ChatSessionGoalView | null;
  latestCompaction?: ChatSessionCompaction | null;
  latestCompactionStatus?: QueryStatus;
  latestRequestEstimate?: ChatTokenEstimateSnapshot | null;
  latestUsageAudit?: ChatUsageAuditSnapshot | null;
  messages: ChatMessage[];
  model?: ChatModelOption | null;
  onCreateCompaction?: () => void;
  compactionBusy?: boolean;
  selectedModel?: ChatModelOption | null;
  session?: ChatSession;
}) {
  const { t } = useTranslation("pages");
  const blockCatalog = useContextBlockCatalog();
  const usage = useMemo(() => chatTokenUsage(messages), [messages]);
  const usageAudit = useMemo(() => latestUsageAudit ?? latestUsageAuditFromEvents(events), [latestUsageAudit, events]);
  const liveAssembly = useMemo(() => latestContextAssemblyFromEvents(events), [events]);
  const assembly = useSavedContextAssembly(session?.sessionCode ?? "", liveAssembly.snapshot?.snapshotSequence ? liveAssembly.snapshot : null, assistantCode, refreshInterval);
  // Reloaded sessions have no audit events; their totals come from the committed steps of `usage-summary`.
  const history = useChatHistoryUsage(session?.sessionCode ?? "", {
    assistantCode,
    workspaceCode: session?.workspaceCode ?? null,
    running,
    refreshInterval,
  });
  const modelLabel = useContextModelLabel(assembly.snapshot?.modelCode ?? null, session?.workspaceCode ?? "");
  const budgetBreakdown = assembly.snapshot ? normalizeContextBudgetBreakdown({
    ...assembly.snapshot.budgetBreakdown,
    estimatedInputTokens: assembly.snapshot.estimatedInputTokens ?? undefined,
    effectiveInputBudget: assembly.snapshot.inputCapacity ?? undefined,
  }) : null;
  const runtimeNotice = useMemo(() => latestShortTermMemoryRuntimeNotice(events), [events]);
  const contextBlocks = useMemo(() => assembly.snapshot ? buildReportedContextMemoryBlocks(assembly.snapshot, (key, options) => t(key, options), blockCatalog) : [], [assembly.snapshot,t,blockCatalog]);
  return (
    <section className="space-y-3 text-sm">
      <ProviderUsagePanel events={events} fallbackSessionUsage={usage} historyUsage={history.view} usageAudit={usageAudit} />
      <div className="space-y-2 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-lowest)] p-3" data-testid="context-short-term-memory-card">
        <ContextOverviewPanel
          breakdown={budgetBreakdown}
          compactionBusy={compactionBusy || latestCompactionStatus?.loading}
          snapshot={assembly.snapshot}
          modelLabel={modelLabel}
          onCreateCompaction={onCreateCompaction}
          session={session}
        />
        <div className="pt-2">
          {runtimeNotice ? <ContextRuntimeNoticePanel notice={runtimeNotice} /> : null}
          <details>
            <summary className="cursor-pointer text-xs font-medium text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.contextPanel.structureDetails")}</summary>
          {assembly.loading ? <p role="status">{t("chat.shortTermMemory.contextPanel.loadingReport")}</p> : assembly.error ? <div role="alert"><p>{assembly.error.message}</p><button type="button" onClick={() => void assembly.retry()}>{t("chat.shortTermMemory.retry")}</button></div> : assembly.snapshot ? <ContextStructurePanel blocks={contextBlocks} assistantCode={assistantCode} sessionCode={session?.sessionCode ?? ""} /> : <p>{t("chat.shortTermMemory.contextPanel.noReport")}</p>}
          </details>
        </div>
      </div>
      {latestCompactionStatus?.error ? (
        <QueryStatusLine
          errorText={t("chat.shortTermMemory.loadFailed")}
          loadingText={t("chat.shortTermMemory.loadingCheckpoint")}
          retryText={t("chat.shortTermMemory.retry")}
          status={latestCompactionStatus}
        />
      ) : null}
    </section>
  );
}

function ChatSessionContextPanel({ snapshot, onCreateCompaction }: { snapshot: ChatRightPanelSnapshot; onCreateCompaction: () => Promise<void> | void }) {
  // PersonAI threads send X-Assistant-Code like the composer does; their usage summary comes from the assistant route.
  return <div className="absolute inset-0 min-h-0 overflow-y-auto overscroll-y-contain"><div className="m-4"><RightContextSidebar assistantCode={assistantCodeOfSession(snapshot.session)} running={snapshot.running} events={snapshot.contextEvents} goal={snapshot.goal} latestCompaction={snapshot.latestCompaction} latestCompactionStatus={snapshot.latestCompactionStatus} latestRequestEstimate={snapshot.latestRequestEstimate} latestUsageAudit={snapshot.latestUsageAudit} messages={snapshot.messages} model={snapshot.model} compactionBusy={snapshot.compactionBusy} onCreateCompaction={onCreateCompaction} selectedModel={snapshot.selectedModel} session={snapshot.session} /></div></div>;
}

function ContextBlock({
  actions,
  children,
  className,
  title,
}: {
  actions?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
  title: React.ReactNode;
}) {
  return (
    <section className={cn("space-y-2 border-b border-[var(--color-outline-variant)] pb-4 last:border-b-0", className)}>
      <div className="flex min-w-0 items-center justify-between gap-[12px]">
        <h3 className="truncate text-xs font-semibold uppercase text-[var(--color-on-surface-variant)]">{title}</h3>
        {actions ? <div className="shrink-0">{actions}</div> : null}
      </div>
      {children}
    </section>
  );
}


function CopyValueButton({
  ariaLabel,
  title,
  value,
}: {
  ariaLabel: string;
  title: string;
  value: string;
}) {
  const [copied, setCopied] = useState(false);
  const resetTimerRef = useRef<number | null>(null);

  useEffect(() => () => {
    if (resetTimerRef.current !== null) window.clearTimeout(resetTimerRef.current);
  }, []);

  async function handleCopy() {
    if (!value.trim()) return;
    try {
      await copyPlainText(value);
      setCopied(true);
      if (resetTimerRef.current !== null) window.clearTimeout(resetTimerRef.current);
      resetTimerRef.current = window.setTimeout(() => setCopied(false), 1400);
    } catch {
      setCopied(false);
    }
  }

  return (
    <button
      aria-label={ariaLabel}
      className="inline-flex size-6 items-center justify-center rounded-md text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] disabled:pointer-events-none disabled:opacity-40"
      disabled={!value.trim()}
      title={title}
      type="button"
      onClick={() => void handleCopy()}
    >
      {copied ? <CheckCircle2 size={14} /> : <Copy size={14} />}
    </button>
  );
}

function ChatAgentSelector({
  locked,
  loading,
  agents,
  onSelect,
  selectedAgentCode,
}: {
  locked?: boolean;
  loading: boolean;
  agents: ChatAgentOption[];
  onSelect: (agentCode: string) => void;
  selectedAgentCode: string;
}) {
  const [open, setOpen] = useState(false);
  const { t } = useTranslation("pages");
  const selectedAgent = agents.find((agent) => agent.agentCode === selectedAgentCode) ?? null;
  const disabled = loading || agents.length === 0 || Boolean(locked);

  return (
    <div className="relative min-w-0">
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <DropdownMenuTrigger
          aria-label={t("chat.management.agentSelector.selectAria")}
          className="inline-flex h-8 w-full min-w-0 items-center gap-[12px] rounded-md border-0 bg-transparent px-2 text-xs text-[var(--color-on-surface-variant)] shadow-none transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] disabled:pointer-events-none disabled:opacity-50"
          disabled={disabled}
          title={locked ? t("chat.management.agentSelector.locked") : undefined}
        >
          <Bot aria-hidden="true" className="size-3.5 shrink-0" />
          <span className="truncate">{loading ? t("chat.management.agentSelector.loading") : selectedAgent?.name ?? t("chat.management.agentSelector.mainAgent")}</span>
          <ChevronDown aria-hidden="true" size={14} />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="max-h-72 min-w-[180px] max-w-[260px] overflow-y-auto p-1.5" side="top" sideOffset={8}>
          {agents.map((agent) => (
            <DropdownMenuItem
              className={cn(
                "w-full flex-col items-start px-3 py-2 pr-8",
                agent.agentCode === selectedAgentCode && "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]",
              )}
              key={agent.agentCode}
              onClick={() => {
                onSelect(agent.agentCode);
              }}
            >
              {agent.agentCode === selectedAgentCode ? <Check aria-hidden="true" className="absolute right-2 top-2 size-4" /> : null}
              <span className="block min-w-0 truncate font-medium">{agent.name}</span>
              <span className="mt-0.5 block min-w-0 truncate text-[11px] text-[var(--color-on-surface-variant)]">
                {agent.agentCode}
              </span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

export function ChatManagementPage() {
  const scopeTabId = useTabPanelScopeId();
  const tabPanelRegistry = useTabPanelRegistry();
  const openRightSidebar = useOpenRightSidebar();
  const tabVisible = useTabVisibility();
  const [initialChatMessage] = useState(() => useTabStore.getState().tabs.find((tab) => tab.id === scopeTabId)?.initialChatMessage);
  const initialMessageSubmitted = useRef(false);
  const contextPanelOpen = useTabStore((state) => state.tabs.find((tab) => tab.id === scopeTabId)?.rightPanelOpen ?? false);
  const [searchParams] = useSearchParams();
  const location = useLocation();
  const navigate = useNavigate();
  const routerSearchText = searchParams.toString();
  const [currentSearchText, setCurrentSearchText] = useState(routerSearchText);
  const currentSearchParams = useMemo(() => new URLSearchParams(currentSearchText), [currentSearchText]);
  const requestedSessionCode = currentSearchParams.get("sessionCode")?.trim() ?? "";
  const requestedDraftCode = currentSearchParams.get("draftCode")?.trim() ?? "";
  const draftProjectCode = currentSearchParams.get("projectCode")?.trim() || undefined;
  const draftDirectoryCode = currentSearchParams.get("directoryCode")?.trim() || undefined;
  const isDraft = Boolean(requestedDraftCode && !requestedSessionCode);
  const [draftDirectories, setDraftDirectories] = useState<Record<string, string | null>>({});
  const draftDirectorySelection = draftDirectories[requestedDraftCode];
  const [promotedDraft, setPromotedDraft] = useState<{ draftCode: string; sessionCode: string } | null>(null);
  const [draftResources] = useState(() => new ChatDraftResources());
  const requestedSourceTab = parseChatSessionSourceTab(currentSearchParams.get("sourceTab"));
  const toast = useToast();
  const { agentReplyEffect, agentReplySpeed } = useTheme();
  const { i18n, t } = useTranslation("pages");
  const userInputLabels = useMemo<ChatUserInputLabels>(() => ({
    ariaLabel: t("chat.userInput.ariaLabel"),
    progress: (current, total) => t("chat.userInput.progress", { current, total }),
    back: t("chat.userInput.back"),
    next: t("chat.userInput.next"),
    continue: t("chat.userInput.continue"),
    confirm: t("chat.userInput.confirm"),
    approve: t("chat.userInput.approve"),
    approveAll: t("chat.userInput.approveAll"),
    rejectAll: t("chat.userInput.rejectAll"),
    approvalTitle: t("chat.userInput.approvalTitle"),
    approvalQuestion: (action: string) => t("chat.userInput.approvalQuestion", { action }),
    approvalFallbackQuestion: t("chat.userInput.approvalFallbackQuestion"),
    approvalTool: t("chat.userInput.approvalTool"),
    approvalExecution: t("chat.userInput.approvalExecution"),
    approvalReason: t("chat.userInput.approvalReason"),
    approvalDirectory: t("chat.userInput.approvalDirectory"),
    approvalParameters: t("chat.userInput.approvalParameters"),
    approvalMissingDetails: t("chat.userInput.approvalMissingDetails"),
    approvalScope: t("chat.userInput.approvalScope"),
    approvalBatch: t("chat.userInput.approvalBatch"),
    approvalBatchHint: t("chat.userInput.approvalBatchHint"),
    approvalWaiting: t("chat.userInput.approvalWaiting"),
    approvalRetry: t("chat.userInput.approvalRetry"),
    approvalChange: t("chat.userInput.approvalChange"),
    responseSubmitted: t("chat.userInput.responseSubmitted"),
    approved: t("chat.userInput.approved"),
    rejected: t("chat.userInput.rejected"),
    reject: t("chat.userInput.reject"),
    continuing: t("chat.userInput.continuing"),
    otherOptionLabel: t("chat.userInput.otherOptionLabel"),
    otherOptionDescription: t("chat.userInput.otherOptionDescription"),
    skipOptionLabel: t("chat.userInput.skipOptionLabel"),
    skipOptionDescription: t("chat.userInput.skipOptionDescription"),
    otherAnswerPlaceholder: t("chat.userInput.otherAnswerPlaceholder"),
    otherAnswerAriaLabel: (index) => t("chat.userInput.otherAnswerAriaLabel", { index }),
  }), [i18n.language, t]);
  const workRailLabels = useChatWorkRailLabels();
  const historyLabels = useChatHistoryLabels();
  const { session: authSession } = useLocalProfile();
  const { preferences: aguiWorkReplayPreferences } = useAguiWorkReplayPreferences();
  const { selectedPrimarySpace, selectedSecondarySpace } = useWorkspaceSpaces();
  const activeWorkspaceCode = (selectedSecondarySpace ?? selectedPrimarySpace)?.workspaceCode ?? "";
  useCreateChatTab(activeWorkspaceCode,draftProjectCode,draftDirectoryCode);
  /** Show a session that already exists on the server and make it active. */
  const revealSession = useStableCallback((session: ChatSession) => {
    reassignRightPanelOwner(session.sessionCode);
    setOptimisticActiveSession(session);
    setSessionGroups((current) => insertSession(current, session));
    activeSessionCodeRef.current = session.sessionCode;
    setActiveSessionCode(session.sessionCode);
    if (selectedModelCode) {
      setSessionModelSelections((current) => ({
        ...current,
        [sessionModelSelectionKey(session.sessionCode, session.agentCode ?? selectedAgentCode)]: selectedModelCode,
      }));
    }
    const sessionParams = new URLSearchParams({ sessionCode: session.sessionCode, workspaceCode: activeWorkspaceCode });
    const path = `/chats?${sessionParams}`;
    useTabStore.getState().updateTab(scopeTabId, {
      path, activeNav: `chat-session:${session.sessionCode}`,
      title: session.title, titleTranslationKey: undefined,
    });
    setCurrentSearchText(sessionParams.toString());
    if (useTabStore.getState().activeTabId === scopeTabId) navigate(path, { replace: true });
    window.dispatchEvent(new CustomEvent("tron:chat-session-created", { detail: session }));
    if (session.projectCode) {
      window.dispatchEvent(new CustomEvent("tron:topic-location-changed", { detail: { oldProjectCode: null, projectCode: session.projectCode } }));
    }
  });
  const promoteDraftSession = useStableCallback((session: ChatSession) => {
    setPromotedDraft({ draftCode: requestedDraftCode, sessionCode: session.sessionCode });
    revealSession(session);
  });
  const handleBranchMessage = useStableCallback(async (message: { messageId: string; sessionId: string }) => {
    const sourceSessionCode = message.sessionId || activeSessionCodeRef.current;
    if (!sourceSessionCode) return;
    try {
      const branched = await branchChatSession(sourceSessionCode, message.messageId);
      setActiveChatDataRefreshKey((current) => current + 1);
      revealSession(branched);
      toast.success(t("chat.management.branchSession.created", { title: branched.title }));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.management.branchSession.failed"), {
        title: t("chat.management.branchSession.failed"),
      });
    }
  });
  const createRuntimeSession = useStableCallback((input: Parameters<typeof createChatSession>[0]) => (
    draftResources.createSession(async () => {
      setCreatingSession(true);
      try {
        // Localized composer labels are not user-assigned session titles.
        const resolvedDraftDirectory = draftDirectorySelection !== undefined ? draftDirectorySelection : (draftDirectoryCode ?? null);
        // Capability page context may only establish a PACK_PAGE origin from
        // the declared `page` surface on the active `/capability-pages/...`
        // route (or a bridge-created session). A keep-alive hidden page, a
        // right-panel tab or a composer action contributes payload at most: it
        // must not hijack an ordinary "New chat" or drop its directory.
        const capabilityPatch = capabilityPatchForRoute(location.pathname);
        const capabilityPageContext = mergeCapabilityContext(null, capabilityPatch);
        const packPageOrigin = packPageOriginFrom(capabilityPatch);
        // PACK_PAGE sessions bind a working directory like manual chats. The
        // backend rejects `directoryCode` together with `projectCode`, so a
        // project-scoped draft sends only its draft directory selection.
        const session = await createChatSession({
          ...input,
          title: undefined,
          projectCode: draftProjectCode,
          directoryCode: draftProjectCode ? undefined : (resolvedDraftDirectory ?? undefined),
          workingDirectoryCode: resolvedDraftDirectory ?? undefined,
          executionMode,
          planMode,
          ...(capabilityPageContext ? { pageContext: capabilityPageContext } : {}),
          ...(packPageOrigin ?? {}),
        });
        if (capabilityPatch) rememberSessionCapabilityContext(session.sessionCode, capabilityPatch);
        promoteDraftSession(session);
        return session;
      } finally {
        setCreatingSession(false);
      }
    })
  ));
  const chatTransportAdapter = useMemo(
    () => getServiceDataSource("chat") === "mock"
      ? createTronMockChatAdapter()
      : createInternalChatAdapter({
          workspaceCode: activeWorkspaceCode,
          getHeaders: () => applyCurrentLocaleHeader(new Headers()),
        }),
    [activeWorkspaceCode],
  );
  const chatRuntimeAdapter = useMemo(() => draftResources.adapt({
    ...chatTransportAdapter, createSession: createRuntimeSession,
  }), [chatTransportAdapter, createRuntimeSession, draftResources]);
  const [activeChatDataRefreshKey, setActiveChatDataRefreshKey] = useState(0);
  const [activeChatReplayRefreshKey, setActiveChatReplayRefreshKey] = useState(0);
  const [shortTermMemoryRefreshKey, setShortTermMemoryRefreshKey] = useState(0);
  const [goalResumeReloads, setGoalResumeReloads] = useState<Record<string, number>>({});
  const goalActionInFlight = useRef(false);
  const groups = useChatSessionGroupList(activeWorkspaceCode, activeChatDataRefreshKey);
  const [sessionGroups, setSessionGroups] = useState<ChatSessionGroup[]>(() => orderSessionGroups(groups));
  const [activeSessionCode, setActiveSessionCode] = useState("");
  const [composerDraftsBySessionCode, setComposerDraftsBySessionCode] = useState<Record<string, string>>(() => (
    initialChatMessage && requestedDraftCode ? { [requestedDraftCode]: initialChatMessage } : {}
  ));
  const [optimisticActiveSession, setOptimisticActiveSession] = useState<ChatSession | null>(null);
  useEffect(() => {
    const onUpdated = (event: Event) => {
      const updated = (event as CustomEvent<{ session?: ChatSession }>).detail?.session;
      if (!updated || updated.workspaceCode !== activeWorkspaceCode) return;
      setSessionGroups((current) => replaceSession(current, updated));
      setOptimisticActiveSession((current) => current?.sessionCode === updated.sessionCode ? updated : current);
      setActiveChatDataRefreshKey((current) => current + 1);
    };
    // Sessions created outside this page (for example a capability surface
    // creating a PACK_PAGE session through the bridge proxy) announce
    // themselves so the list shows them before the next list refetch lands.
    const onCreated = (event: Event) => {
      const detail = (event as CustomEvent<ChatSession | { session?: ChatSession } | undefined>).detail;
      // `tron:chat-session-created` carries the session as its detail (same
      // shape as `revealSession` and the sidebar listener); also tolerate a
      // wrapper object from other dispatchers.
      const created = detail && typeof detail === "object" && "sessionCode" in detail
        ? detail as ChatSession
        : (detail as { session?: ChatSession } | undefined)?.session;
      if (!created || created.workspaceCode !== activeWorkspaceCode) return;
      setSessionGroups((current) => insertSession(current, created));
      setActiveChatDataRefreshKey((current) => current + 1);
    };
    window.addEventListener("tron:chat-session-updated", onUpdated);
    window.addEventListener("tron:chat-session-created", onCreated);
    return () => {
      window.removeEventListener("tron:chat-session-updated", onUpdated);
      window.removeEventListener("tron:chat-session-created", onCreated);
    };
  }, [activeWorkspaceCode]);
  const requestedSession = requestedSessionCode ? findSession(sessionGroups, requestedSessionCode) : undefined;
  const optimisticSession = optimisticActiveSession
    && optimisticActiveSession.sessionCode === (requestedSessionCode || activeSessionCode)
    ? optimisticActiveSession
    : undefined;
  const resolvedActiveSessionCode = requestedSession?.sessionCode ?? optimisticSession?.sessionCode ?? activeSessionCode;
  const selectedSession = isDraft ? undefined : requestedSession
    ?? optimisticSession
    ?? (!requestedSessionCode && resolvedActiveSessionCode ? findSession(sessionGroups, resolvedActiveSessionCode) : undefined);
  const activeSession = selectedSession ?? (
    !isDraft && !requestedSessionCode && !requestedSourceTab && !activeSessionCode
      ? firstSessionForSourceTab(sessionGroups, defaultChatSessionSourceTab)
      : undefined
  );
  // Latest active session for async callbacks (approval may resolve after a switch).
  const latestActiveSessionCodeRef = useRef(activeSession?.sessionCode ?? "");
  latestActiveSessionCodeRef.current = activeSession?.sessionCode ?? "";
  const { items: workspaceDirectories } = useDirectories(activeWorkspaceCode);
  const activeDirectoryCode = activeSession
    ? (activeSession.directoryCode ?? activeSession.workingDirectoryCode ?? null)
    : (draftDirectorySelection !== undefined ? draftDirectorySelection : (draftDirectoryCode ?? null));
  const rightPanelDefaultFileRoot = useMemo(() => {
    if (!activeDirectoryCode) return null;
    const matched = workspaceDirectories.find((item) => item.directoryCode === activeDirectoryCode);
    return matched?.available ? matched.path : null;
  }, [activeDirectoryCode, workspaceDirectories]);
  const [runtimeRunState, setRuntimeRunState] = useState<ChatRuntimeRunState | null>(null);
  const [planApproving, setPlanApproving] = useState(false);
  const [artifactPreview, setArtifactPreview] = useState<{
    sessionCode: string;
    workspaceCode: string;
    runCode: string;
    item: UiChatArtifactItem;
  } | null>(null);
  const { mode: executionMode, saving: savingExecutionMode, changeMode: changeExecutionMode, planMode, applyPlan } = useChatExecutionMode(
    activeSession,
    isDraft ? requestedDraftCode : "",
    useStableCallback((updated: ChatSession) => {
      setSessionGroups((current) => replaceSession(current, updated));
      setOptimisticActiveSession((current) => current?.sessionCode === updated.sessionCode ? updated : current);
      setActiveChatDataRefreshKey((current) => current + 1);
      window.dispatchEvent(new Event("tron:chat-session-updated"));
    }),
  );
  const {
    plan: sessionPlan,
    planLoading: sessionPlanLoading,
    planError: sessionPlanError,
    artifacts: sessionArtifacts,
    artifactsLoading: sessionArtifactsLoading,
    artifactsError: sessionArtifactsError,
    reloadPlan: reloadSessionPlan,
    reloadArtifacts: reloadSessionArtifacts,
    setPlan: setSessionPlan,
  } = useSessionPlan(activeSession?.sessionCode ?? "", activeChatDataRefreshKey);
  useEffect(() => {
    setArtifactPreview(null);
  }, [activeSession?.sessionCode]);
  const currentSessionRunActive = Boolean(runtimeRunState?.active && runtimeRunState.sessionCode === activeSession?.sessionCode);
  useChatGeneratedTitle(activeSession, useStableCallback((updated: ChatSession) => {
    window.dispatchEvent(new CustomEvent("tron:chat-session-updated", {
      detail: { session: updated },
    }));
  }));
  const latestCompactionState = useChatLatestCompactionState(activeSession?.sessionCode ?? "", shortTermMemoryRefreshKey);
  const goalPollKey = useChatContextRefreshInterval(activeSession?.sessionCode ?? "", tabVisible && currentSessionRunActive, 3_000);
  const activeGoalState = useChatSessionLatestGoalState(activeSession?.sessionCode ?? "", shortTermMemoryRefreshKey + goalPollKey);
  const latestCompaction = latestCompactionState.data;
  const activeGoal = activeGoalState.data;
  useEffect(() => {
    if (activeGoal?.goal.status !== "ACTIVE" || !activeSession || activeGoal.goal.sessionCode !== activeSession.sessionCode || (activeSession.executionMode === "AUTO_APPROVE" && !activeSession.planMode)) return;
    // Activation commits the mode on the backend in the same transaction.
    const updated: ChatSession = { ...activeSession, executionMode: "AUTO_APPROVE", planMode: false };
    setSessionGroups((current) => replaceSession(current, updated));
    setOptimisticActiveSession((current) => current?.sessionCode === updated.sessionCode ? updated : current);
  }, [activeGoal?.goal.status, activeSession]);
  const latestCompactionStatus = useMemo<QueryStatus>(() => ({
    loading: latestCompactionState.loading,
    error: latestCompactionState.error,
    retry: latestCompactionState.retry,
  }), [latestCompactionState.error, latestCompactionState.loading, latestCompactionState.retry]);
  const goalStatus = useMemo<QueryStatus>(() => ({
    loading: activeGoalState.loading,
    error: activeGoalState.error,
    retry: activeGoalState.retry,
  }), [activeGoalState.error, activeGoalState.loading, activeGoalState.retry]);
  // Context inspection is an explicit, separate read from ordinary public history.
  const contextInspectionSessionCode = tabVisible && contextPanelOpen ? activeSession?.sessionCode ?? "" : "";
  const liveContextRefreshKey = useChatContextRefreshInterval(contextInspectionSessionCode, currentSessionRunActive);
  const aguiEvents = useChatAguiEvents(contextInspectionSessionCode, activeChatDataRefreshKey + shortTermMemoryRefreshKey + liveContextRefreshKey);
  const aguiProtocolEvents = useChatAguiProtocolEvents(contextInspectionSessionCode, activeChatReplayRefreshKey + shortTermMemoryRefreshKey + liveContextRefreshKey);
  const visibleMessages = useChatMessageListBySession(contextInspectionSessionCode, activeChatDataRefreshKey, { suppressErrorToast: true });
  const [creatingSession, setCreatingSession] = useState(false);
  const [chatModels, setChatModels] = useState<ModelSelectOption[]>([]);
  const [selectedModelCode, setSelectedModelCode] = useState("");
  const [selectedReasoningEffort, setSelectedReasoningEffort] = useState<ReasoningEffort | null>(null);
  const [sessionModelSelections, setSessionModelSelections] = useState<Record<string, string>>(() => readChatSessionModelSelections());
  const [modelsLoading, setModelsLoading] = useState(false);
  const [chatAgents, setChatAgents] = useState<ChatAgentOption[]>([]);
  const [selectedAgentCode, setSelectedAgentCode] = useState(mainChatAgentOption.agentCode);
  const agentSelectionSessionRef = useRef("");
  const manualAgentOverrideRef = useRef<{ sessionKey: string; agentCode: string } | null>(null);
  const [agentsLoading, setAgentsLoading] = useState(false);
  const [systemModelsRefreshingCode, setSystemModelsRefreshingCode] = useState("");
  const compactingSessionCode = runtimeRunState?.active && runtimeRunState.operationKind === "ContextCompaction" ? runtimeRunState.sessionCode : "";
  const [goalActionSessionCode, setGoalActionSessionCode] = useState("");
  const [pendingAttachmentsBySessionCode, setPendingAttachmentsBySessionCode] = useState<
    Record<string, ChatMessageAttachment[]>
  >({});
  const [attachmentUploadPending, setAttachmentUploadPending] = useState(false);
  const [rightPanelSnapshots, setRightPanelSnapshots] = useState<
    Record<string, ChatRightPanelSnapshot>
  >({});
  const desktopBridge = useMemo(() => new DesktopBridge(), []);

  // Keep the runtime that owns the first send mounted when its draft gets a server ID.
  const composerSessionCode = isDraft
    ? requestedDraftCode
    : promotedDraft && activeSession?.sessionCode === promotedDraft.sessionCode
      ? promotedDraft.draftCode
      : activeSession?.sessionCode ?? "";
  const composer = composerSessionCode
    ? composerDraftsBySessionCode[composerSessionCode] ?? ""
    : "";
  const pendingAttachments = composerSessionCode
    ? pendingAttachmentsBySessionCode[composerSessionCode] ?? []
    : [];
  const setComposer = useCallback(
    (value: string | ((current: string) => string)) => {
      if (!composerSessionCode) return;
      setComposerDraftsBySessionCode((current) => {
        const previous = current[composerSessionCode] ?? "";
        const nextValue = typeof value === "function" ? value(previous) : value;
        if (nextValue === previous) return current;
        return { ...current, [composerSessionCode]: nextValue };
      });
    },
    [composerSessionCode],
  );
  const setPendingAttachments = useCallback(
    (
      value: ChatMessageAttachment[] | ((current: ChatMessageAttachment[]) => ChatMessageAttachment[]),
    ) => {
      if (!composerSessionCode) return;
      setPendingAttachmentsBySessionCode((current) => {
        const previous = current[composerSessionCode] ?? [];
        const nextValue = typeof value === "function" ? value(previous) : value;
        if (nextValue === previous) return current;
        return { ...current, [composerSessionCode]: nextValue };
      });
    },
    [composerSessionCode],
  );

  const { openTab, reassignOwner: reassignRightPanelOwner } = useRightPanelTabs(activeSession?.sessionCode);

  const openMarkdownInternalLink = useCallback((url: string) => {
    const normalizedUrl = url.trim();
    if (!normalizedUrl) return;
    openTab({
      key: `markdown-page:${normalizedUrl}`,
      stableId: `markdown-page:${normalizedUrl}`,
      label: normalizedUrl,
      url: normalizedUrl,
      children: null,
    });
  }, [openTab]);
  const openMarkdownExternalLink = useCallback((url: string) => {
    if (!desktopBridge.isDesktop()) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }

    // 桌面端：走 IPC 让主进程打开系统浏览器
    // fire-and-forget：主进程立即返回，不等浏览器打开，
    // 避免渲染进程后续处理抢回焦点导致浏览器窗口层级变低
    void desktopBridge.openTargetPage({ mode: "browser", url }).catch(() => {
      toast.error(t("chat.markdownLink.openExternalFailed"));
    });
  }, [desktopBridge, toast, t]);

  const activeSessionCodeRef = useRef("");
  const modelSelectionSessionRef = useRef("");
  const requestedSessionCodeSyncedRef = useRef("");
  const autoEnsuredSystemAgentsRef = useRef(new Set<string>());
  const systemModelsInFlightRef = useRef(new Set<string>());
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const submitterRef = useRef<AgentChatSubmitter | null>(null);
  const attachmentFileInputRef = useRef<HTMLInputElement | null>(null);
  const selectedAgent = chatAgents.find((agent) => agent.agentCode === selectedAgentCode) ?? null;
  const readiness = useModelReadiness().data ?? null;
  const navigateToModelSetup = useModelSetupNavigation();
  const autoChatReady = readiness ? readiness.autoChatReady : chatModels.some((model) => model.enabled);
  const agentScopedModels = useMemo(
    () => modelsForAgent(chatModels, selectedAgent, t(autoModelRoutes.TEXT.labelKey), autoChatReady),
    [autoChatReady, chatModels, selectedAgent, t],
  );
  const hasEnabledInternalModel = useMemo(
    () => selectedAgent?.kind !== "system" && agentScopedModels.some((model) => model.enabled),
    [agentScopedModels, selectedAgent?.kind],
  );
  const hasAvailableSystemAgent = useMemo(
    () => chatAgents.some((agent) => agent.kind === "system"),
    [chatAgents],
  );
  const showInternalModelSetupNotice = Boolean(
    selectedAgent?.kind !== "system"
    && !modelsLoading
    && !hasEnabledInternalModel
    && readiness
    && !readiness.chatReady,
  );
  const selectedModel = agentScopedModels.find((model) => model.optionCode === selectedModelCode) ?? null;
  const selectedModelAgentCode = inferChatAgentCodeFromModel(selectedModel, selectedAgentCode || mainChatAgentOption.agentCode);
  const effectiveAgentCode = selectedModelAgentCode || selectedAgentCode || mainChatAgentOption.agentCode;
  const selectedMainAgentModel = selectedModel?.source === "internal-agent" ? selectedModel : null;
  const selectedReasoningEffortOptions = useMemo(() => {
    const rawEfforts = selectedModel?.supportedReasoningEfforts?.length
      ? selectedModel.supportedReasoningEfforts
      : selectedModel?.source === "system-agent" && effectiveAgentCode === "codex"
        ? (["Minimal", "Low", "Medium", "High", "XHigh"] as const)
        : [];
    const supported = new Set(rawEfforts);
    return reasoningEffortOptions
      .filter((option) => supported.has(option.value))
      .map((option) => ({
        ...option,
        label: t(`common:reasoningEffort.values.${option.value}`, option.label),
      }));
  }, [effectiveAgentCode, selectedModel?.source, selectedModel?.supportedReasoningEfforts, t]);
  const selectedModelDefaultReasoningEffort = selectedMainAgentModel?.defaultReasoningEffort ?? null;
  const hasActiveSession = Boolean(activeSession);
  const agentSelectionLocked = Boolean(
    agentsLoading
    || chatAgents.length === 0
    || creatingSession
    || currentSessionRunActive
    || (activeSession?.sessionCode && compactingSessionCode === activeSession.sessionCode),
  );
  const modelEmptyLabel = isMainChatAgent(effectiveAgentCode)
    ? t("chat.management.modelEmpty.noTextModel")
    : t("chat.management.modelEmpty.noneForAgent", { name: selectedAgent?.name ?? effectiveAgentCode });
  const currentUserDisplayName = authSession?.user.displayName || authSession?.user.username || "";
  const { createInspectionAttachmentUpload } = useInspection();

  function createSendInput(
    session: ChatSession,
    content: string,
    attachments: ChatMessageAttachment[],
  ): SendChatMessageInput | null {
    if (savingExecutionMode || !selectedModel || !selectedModel.enabled) return null;
    const selectedDomainCode = useNavigationStore.getState().selectedDomainCode;
    const input: SendChatMessageInput = {
      agentCode: effectiveAgentCode,
      clientCapabilities: { userInputRequests: true },
      content,
      navigationDomainCode: selectedDomainCode || null,
      taskCode: session.taskCode,
      workspaceCode: session.workspaceCode,
    };
    // Keep capability-originated sessions anchored to their pack page and any
    // attached business payload on every follow-up message.
    const pageContext = mergeCapabilityContext(
      pageContextFromPackPageSession(session),
      getSessionCapabilityContext(session.sessionCode),
    );
    if (pageContext) input.pageContext = pageContext;
    if (attachments.length) input.attachments = attachments;
    if (selectedModel.source === "system-agent") {
      input.systemModelId = selectedModel.modelName;
      input.reasoningEffort = selectedReasoningEffort;
    } else {
      // The selector always sends the complete selection. In particular Auto
      // intentionally does not include a physical modelCode.
      input.modelSelection = selectedModel.modelSelection;
      input.reasoningEffort = selectedReasoningEffort;
    }
    return input;
  }

  function toPageChatSession(session: RuntimeChatSession): ChatSession {
    return {
      ...session,
      sourceType: session.sourceType ?? undefined,
    };
  }

  // `/plan` mirrors the composer command menu. A bare `/plan` toggles plan mode;
  // `/plan <description>` switches plan mode on before the description is sent,
  // so the run is admitted with the mode already stored on the session.
  const setPlanning = useStableCallback(async (next: boolean, code?: string) => {
    if (activeGoal?.goal.status === "ACTIVE" || activeSession?.status === "ARCHIVED" || savingExecutionMode) return false;
    if (!(await applyPlan(next, code))) return false;
    toast.info(next ? t("chat.management.composer.planModeEntered") : t("chat.management.composer.planModeExited"));
    return true;
  });
  const selectPlan = useStableCallback((exactEnter: boolean) => {
    if (creatingSession || savingExecutionMode || activeGoal?.goal.status === "ACTIVE" || activeSession?.status === "ARCHIVED") return false;
    if (exactEnter || !planMode) {
      const composer = composerRef.current;
      void setPlanning(!planMode, isDraft ? undefined : activeSession?.sessionCode).then((saved) => {
        if (saved) requestAnimationFrame(() => {
          if (composer?.isConnected && document.activeElement === document.body) composer.focus();
        });
      });
    }
    return true;
  });
  // Draft promotion remounts the runtime. Submit through the committed session
  // after the previous command has released the runtime's submission guard.
  const [pendingPlanSend, setPendingPlanSend] = useState<{
    code: string;
    planned: boolean;
    input: Parameters<AgentChatSubmitter["submit"]>[0];
    resolve: (sent: boolean) => void;
  } | null>(null);
  const submitAfterPlanChange = useStableCallback((code: string, planned: boolean, input: Parameters<AgentChatSubmitter["submit"]>[0]) =>
    new Promise<boolean>((resolve) => setPendingPlanSend({ code, planned, input, resolve })));
  useEffect(() => {
    if (!pendingPlanSend || creatingSession || savingExecutionMode) return;
    const { code, planned, input, resolve } = pendingPlanSend;
    setPendingPlanSend(null);
    // Entering plan mode must wait until the saved mode is visible locally;
    // leaving it is already persisted atomically by the plan approval call.
    if (activeSession?.sessionCode !== code || !submitterRef.current || (planned && !planMode)) {
      resolve(false);
      return;
    }
    // The runtime reports acceptance even when its stream subsequently fails.
    let failed = false;
    void submitterRef.current.submit(input, planned ? undefined : () => { failed = true; })
      .then((accepted) => resolve(accepted && !failed), () => resolve(false));
  }, [pendingPlanSend, creatingSession, savingExecutionMode, activeSession?.sessionCode, planMode]);

  const runPlanCommand = useStableCallback(async (session: RuntimeChatSession, intent: "toggle" | "ensure", input?: Parameters<AgentChatSubmitter["submit"]>[0]) => {
    // Runtime metadata may predate a toolbar change. Prefer the current session.
    const current = session.sessionCode === activeSession?.sessionCode || isDraft ? planMode : !!session.planMode;
    if (intent === "toggle") return setPlanning(!current, session.sessionCode);
    if (!input || (!current && !(await setPlanning(true, session.sessionCode)))) return false;
    return submitAfterPlanChange(session.sessionCode, true, input);
  });

  const createRuntimeSendInput = useCallback(
    (session: RuntimeChatSession, content: string, attachments: ChatMessageAttachment[]) => (
      createSendInput(toPageChatSession(session), content, attachments)
    ),
    [effectiveAgentCode, selectedModel, selectedReasoningEffort, savingExecutionMode],
  );

  useEffect(() => {
    if (!initialChatMessage || initialMessageSubmitted.current || !isDraft || !tabVisible) return;
    if (composer !== initialChatMessage) {
      initialMessageSubmitted.current = true;
      useTabStore.getState().updateTab(scopeTabId, { initialChatMessage: undefined });
      return;
    }
    if (!selectedModel?.enabled || savingExecutionMode || creatingSession || !submitterRef.current) return;
    // Claim before submitting: StrictMode and model updates must not send twice.
    initialMessageSubmitted.current = true;
    useTabStore.getState().updateTab(scopeTabId, { initialChatMessage: undefined });
    setComposer("");
    const restoreDraft = () => setComposer((current) => current || initialChatMessage);
    void submitterRef.current.submit({ content: initialChatMessage }).then((accepted) => {
      if (!accepted) restoreDraft();
    }).catch((error: unknown) => {
      restoreDraft();
      toast.error(error instanceof Error ? error.message : String(error));
    });
  }, [initialChatMessage, isDraft, tabVisible, composer, selectedModel, savingExecutionMode, creatingSession, scopeTabId, setComposer, toast]);

  const handleRuntimeSessionChange = useCallback((nextSession: RuntimeChatSession | null) => {
    if (!nextSession) return;
    if (nextSession) {
      setSessionGroups((current) => replaceSession(current, toPageChatSession(nextSession)));
      window.dispatchEvent(new Event("tron:chat-session-updated"));
    }
    setActiveChatDataRefreshKey((current) => current + 1);
    setActiveChatReplayRefreshKey((current) => current + 1);
  }, []);

  const sending = currentSessionRunActive;
  const handleRuntimeRunStateChange = useStableCallback((state: ChatRuntimeRunState) => {
    setRuntimeRunState(state);
    if (!state.active && state.sessionCode) {
      const finishedKey = `${activeWorkspaceCode}:${state.sessionCode}`;
      if (manualAgentOverrideRef.current?.sessionKey === finishedKey) {
        manualAgentOverrideRef.current = null;
      }
      window.setTimeout(() => setActiveChatDataRefreshKey((current) => current + 1), 1500);
      window.setTimeout(() => setActiveChatDataRefreshKey((current) => current + 1), 3500);
    }
    if (state.sessionCode) {
      setActiveChatDataRefreshKey((current) => current + 1);
      setShortTermMemoryRefreshKey((current) => current + 1);
    }
  });

  const approvePlanReview = useStableCallback(async () => {
    const session = activeSession;
    if (
      !session
      || !sessionPlan
      || sessionPlan.sessionCode !== session.sessionCode
      || sessionPlan.status !== "DRAFT"
      || planApproving
    ) return;
    setPlanApproving(true);
    const followUp = t("chat.management.planReview.followUp");
    try {
      // Approval persists APPROVED and leaves plan mode atomically on the backend.
      const approval = await approveSessionPlan(session.sessionCode, sessionPlan.revision);
      const approvedPlan: ChatSessionPlanDetail = {
        ...sessionPlan,
        ...approval.plan,
        content: sessionPlan.content,
        status: "APPROVED",
        approvedRevision: approval.plan.approvedRevision ?? sessionPlan.revision,
        approvedAt: approval.plan.approvedAt ?? sessionPlan.approvedAt ?? null,
      };
      setSessionPlan(approvedPlan);

      const approvedSession: ChatSession = {
        ...session,
        ...approval.session,
        planMode: false,
      };
      setSessionGroups((current) => replaceSession(current, approvedSession));
      setOptimisticActiveSession((current) => (
        current?.sessionCode === session.sessionCode ? approvedSession : current
      ));
      setActiveChatDataRefreshKey((current) => current + 1);
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", {
        detail: { session: approvedSession },
      }));

      if (latestActiveSessionCodeRef.current !== session.sessionCode) return;
      const sent = await submitAfterPlanChange(session.sessionCode, false, { content: followUp });
      if (sent) {
        toast.success(t("chat.management.planReview.approved"));
        return;
      }
      if (latestActiveSessionCodeRef.current !== session.sessionCode) return;
      // Approval is already persisted; restore the follow-up text so it can be
      // sent again from the composer without risking persisted plan state.
      setComposerDraftsBySessionCode((current) => (
        current[session.sessionCode] ? current : { ...current, [session.sessionCode]: followUp }
      ));
      toast.error(t("chat.management.planReview.followUpFailed"));
    } catch (error) {
      if (isApiError(error) && error.status === 409) {
        toast.error(t("chat.management.planReview.versionConflict"));
        void reloadSessionPlan();
      } else {
        toast.error(error instanceof Error && error.message.trim()
          ? error.message
          : t("chat.management.planReview.approveFailed"));
      }
    } finally {
      setPlanApproving(false);
    }
  });

  const planReviewVisible = Boolean(activeSession)
    && planMode
    && sessionPlan?.status === "DRAFT"
    && !sending
    && !savingExecutionMode
    && activeSession?.lastRunStatus !== "AWAITING_USER_INPUT";

  const openArtifactPreview = useCallback((item: ChatSessionArtifactItem) => {
    if (!activeSession) return;
    setArtifactPreview({
      sessionCode: activeSession.sessionCode,
      workspaceCode: activeSession.workspaceCode || activeWorkspaceCode,
      runCode: item.runCode,
      item: {
        id: item.id,
        display: item.display,
        description: item.description ?? undefined,
        mediaType: item.mediaType ?? undefined,
        byteSize: item.byteSize ?? undefined,
        actions: item.actions ?? [],
      },
    });
  }, [activeSession, activeWorkspaceCode]);

  const saveArtifact = useCallback(async (item: ChatSessionArtifactItem) => {
    if (!activeSession) return;
    const sessionCode = activeSession.sessionCode;
    const workspaceCode = activeSession.workspaceCode || activeWorkspaceCode;
    const saveFailed = t("chat.artifactPreview.saveFailed", { name: item.display });
    const desktop = window.tronDesktop;
    if (desktop?.invoke) {
      try {
        const result = await desktop.invoke("artifact:save", {
          sessionCode,
          runCode: item.runCode,
          itemId: item.id,
          workspaceCode,
        }) as { status?: string; message?: string } | null | undefined;
        if (result?.status === "cancelled") return;
        if (result?.status === "saved") {
          toast.success(t("chat.artifactPreview.saveSuccess", { name: item.display }));
          return;
        }
        toast.error(saveFailed);
      } catch {
        toast.error(saveFailed);
      }
      return;
    }
    const query = new URLSearchParams({ disposition: "attachment" });
    if (workspaceCode) query.set("workspaceCode", workspaceCode);
    const anchor = document.createElement("a");
    anchor.href = `/api/v1/chats/sessions/${encodeURIComponent(sessionCode)}/artifacts/${encodeURIComponent(item.runCode)}/${encodeURIComponent(item.id)}/content?${query.toString()}`;
    anchor.download = "";
    anchor.rel = "noopener";
    anchor.style.display = "none";
    document.body.appendChild(anchor);
    try {
      anchor.click();
      toast.success(t("chat.artifactPreview.saveSuccess", { name: item.display }));
    } catch {
      toast.error(saveFailed);
    } finally {
      anchor.remove();
    }
  }, [activeSession, activeWorkspaceCode, t, toast]);

  async function uploadAttachmentForActiveSession(
    file: File,
    options: Omit<Parameters<typeof uploadChatSessionAttachment>[1], "file"> = {},
  ): Promise<ChatMessageAttachment | null> {
    const targetSession = activeSession;
    if (!targetSession && isDraft) return draftResources.stage({ ...options, file });
    if (!targetSession) {
      toast.warning(t("chat.management.toasts.attachNoSession"), { title: t("chat.management.toasts.sessionRequiredTitle") });
      return null;
    }

    setAttachmentUploadPending(true);
    try {
      const attachment = await uploadChatSessionAttachment(targetSession, {
        ...options,
        file,
      });
      return activeSessionCodeRef.current === targetSession.sessionCode
        ? attachment
        : null;
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.management.toasts.attachmentUploadFailed"), {
        title: t("chat.management.toasts.attachmentUploadFailed"),
      });
      return null;
    } finally {
      setAttachmentUploadPending(false);
    }
  }

  async function handleAttachmentFile(file: File) {
    const attachment = await uploadAttachmentForActiveSession(file, {
      kind: file.type.startsWith("image/") ? "image" : "file",
      summary: file.name,
    });
    if (!attachment) return;
    setPendingAttachments((current) => [...current, attachment]);
  }

  async function handleAttachmentFileInputChange(
    event: ChangeEvent<HTMLInputElement>,
  ) {
    const file = event.currentTarget.files?.item(0);
    event.currentTarget.value = "";
    if (!file) return;
    await handleAttachmentFile(file);
  }

  async function handleInspectionConfirm(result: TargetPageFrameInspectionResult) {
    try {
      const inspection = await createInspectionAttachmentUpload(result);
      const attachment = await uploadAttachmentForActiveSession(inspection.file, {
        kind: inspection.kind,
        metadata: inspection.metadata,
        summary: inspection.summary,
      });
      if (!attachment) return;

      const content = inspectionMessageContent(result);
      if (inspectionSubmitMode(result) === "send" && selectedModel) {
        const accepted = await submitterRef.current?.submit({ content, attachments: [attachment] });
        if (accepted) return;
      }
      if (content) setComposer(content);
      setPendingAttachments((current) => [...current, attachment]);
      if (inspectionSubmitMode(result) === "send" && !selectedModel) {
        toastManager.add({
        type: "warning",
        title: t("chat.management.toasts.modelRequiredTitle"),
        description: t("chat.management.toasts.selectModelFirst"),
        actionProps: { children: t("modelProviders.titles.providers"), onClick: () => navigate("/settings/model-providers") },
      });
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.management.toasts.annotationUploadFailed"), {
        title: t("chat.management.toasts.attachmentUploadFailed"),
      });
    }
  }

  const handleInspectionConfirmForRightPanel = useStableCallback(handleInspectionConfirm);

  const replaceChatSearchParams = useCallback((update: (next: URLSearchParams) => void) => {
    if (useTabStore.getState().activeTabId !== scopeTabId) return;
    const currentPathname = "/chats";
    const currentSearch = currentSearchText;
    const next = new URLSearchParams(currentSearch);
    update(next);
    const nextSearch = next.toString();
    if (nextSearch === currentSearch) {
      if (currentSearchText !== nextSearch) setCurrentSearchText(nextSearch);
      return;
    }
    setCurrentSearchText(nextSearch);
    navigate(`${currentPathname}${nextSearch ? `?${nextSearch}` : ""}`, { replace: true });
  }, [currentSearchText, navigate, scopeTabId]);

  useEffect(() => {
    setCurrentSearchText(routerSearchText);
  }, [routerSearchText]);

  function selectSourceTab(sourceTab: ChatSessionSourceTab) {
    writeStoredChatSessionSourceTab(sourceTab);
  }

  useEffect(() => {
    setSessionGroups(orderSessionGroups(groups));
  }, [groups]);

  useEffect(() => {
    const activeSession = requestedSessionCode
      ? findSession(sessionGroups, requestedSessionCode)
      : undefined;
    if (!activeSession?.title.trim()) return;
    const tab = useTabStore
      .getState()
      .getAllTabs().find((item) => item.activeNav === `chat-session:${activeSession.sessionCode}`);
    if (tab && (tab.title !== activeSession.title || tab.titleTranslationKey)) {
      useTabStore.getState().updateTab(tab.id, {
        title: activeSession.title,
        titleTranslationKey: undefined,
      });
      window.dispatchEvent(
        new CustomEvent("tron:chat-session-updated", { detail: { session: activeSession } })
      );
    }
  }, [requestedSessionCode, sessionGroups]);

  useEffect(() => {
    const refresh = () => setActiveChatDataRefreshKey((current) => current + 1);
    window.addEventListener(CHAT_SESSIONS_REMOVED_EVENT, refresh);
    return () => window.removeEventListener(CHAT_SESSIONS_REMOVED_EVENT, refresh);
  }, []);


  useEffect(() => {
    if (!optimisticActiveSession) return;
    if (requestedSession?.sessionCode === optimisticActiveSession.sessionCode) {
      setOptimisticActiveSession(null);
    }
  }, [optimisticActiveSession, requestedSession?.sessionCode]);

  useEffect(() => {
    if (!requestedSessionCode) {
      requestedSessionCodeSyncedRef.current = "";
      return;
    }
    if (requestedSessionCodeSyncedRef.current === requestedSessionCode && activeSessionCode === requestedSessionCode) return;
    if (!findSession(sessionGroups, requestedSessionCode)) return;
    activeSessionCodeRef.current = requestedSessionCode;
    setActiveSessionCode(requestedSessionCode);
    const sourceTab = sourceTabForSessionCode(sessionGroups, requestedSessionCode);
    if (sourceTab) selectSourceTab(sourceTab);
    requestedSessionCodeSyncedRef.current = requestedSessionCode;
  }, [activeSessionCode, requestedSessionCode, sessionGroups]);

  useEffect(() => {
    if (isDraft || !requestedSourceTab) return;
    selectSourceTab(requestedSourceTab);
    if (!sessionGroups.length) return;

    if (requestedSessionCode) {
      const requestedSessionSourceTab = sourceTabForSessionCode(sessionGroups, requestedSessionCode);
      if (requestedSessionSourceTab && requestedSessionSourceTab !== requestedSourceTab) {
        replaceChatSearchParams((next) => {
          next.set("sourceTab", requestedSessionSourceTab);
        });
      }
      return;
    }

    const nextSession = firstSessionForSourceTab(sessionGroups, requestedSourceTab);
    if (nextSession) {
      activeSessionCodeRef.current = nextSession.sessionCode;
      setActiveSessionCode(nextSession.sessionCode);
      replaceChatSearchParams((next) => {
        next.set("sessionCode", nextSession.sessionCode);
        next.set("sourceTab", requestedSourceTab);
      });
      return;
    }

    if (!requestedSessionCode && !activeSessionCodeRef.current) return;
    activeSessionCodeRef.current = "";
    setActiveSessionCode("");
    replaceChatSearchParams((next) => {
      next.delete("sessionCode");
      next.set("sourceTab", requestedSourceTab);
    });
  }, [isDraft, replaceChatSearchParams, requestedSessionCode, requestedSourceTab, sessionGroups]);

  useEffect(() => {
    let active = true;
    let requestSeq = 0;

    async function loadModels() {
      const currentSeq = ++requestSeq;
      if (!activeWorkspaceCode) {
        setChatModels([]);
        setSelectedModelCode("");
        return;
      }

      setModelsLoading(true);
      try {
        const options = await fetchModelSelectOptions(activeWorkspaceCode);
        if (!active || currentSeq !== requestSeq) return;
        const models = availableChatModels(options);
        setChatModels(models);
      } catch (error) {
        if (active && currentSeq === requestSeq) {
          setChatModels([]);
          setSelectedModelCode("");
          toast.error(error instanceof Error ? error.message : t("chat.management.toasts.modelLoadFailed"), { title: t("chat.management.toasts.modelLoadFailedTitle") });
        }
      } finally {
        if (active && currentSeq === requestSeq) setModelsLoading(false);
      }
    }

    const refreshModels = () => { void loadModels(); };
    refreshModels();
    window.addEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refreshModels);
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, refreshModels);

    return () => {
      active = false;
      window.removeEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refreshModels);
      window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, refreshModels);
    };
  }, [activeWorkspaceCode, toast]);

  useEffect(() => {
    let active = true;

    async function loadAgents() {
      if (!activeWorkspaceCode) {
        setChatAgents([]);
        setSelectedAgentCode(mainChatAgentOption.agentCode);
        return;
      }

      setAgentsLoading(true);
      try {
        const [internalRecords, systemRecords] = getServiceDataSource("agent") === "api"
          ? await Promise.all([
            fetchWorkspaceInternalAgents(activeWorkspaceCode),
            fetchWorkspaceSystemAgents(activeWorkspaceCode),
          ])
          : [
            listWorkspaceInternalAgentsMock(activeWorkspaceCode),
            listWorkspaceSystemAgentsMock(activeWorkspaceCode),
          ];
        if (!active) return;
        const agents = availableChatAgents(internalRecords, systemRecords);
        setChatAgents(agents);
        setSelectedAgentCode((current) => (
          current && agents.some((agent) => agent.agentCode === current)
            ? current
            : mainChatAgentOption.agentCode
        ));
      } catch (error) {
        if (active) {
          setChatAgents([]);
          setSelectedAgentCode(mainChatAgentOption.agentCode);
          toast.error(error instanceof Error ? error.message : t("chat.management.toasts.agentLoadFailed"), { title: t("chat.management.toasts.agentLoadFailedTitle") });
        }
      } finally {
        if (active) setAgentsLoading(false);
      }
    }

    const refreshAgents = () => { void loadAgents(); };
    refreshAgents();
    window.addEventListener(INTERNAL_AGENT_REGISTRY_CHANGED_EVENT, refreshAgents);

    return () => {
      active = false;
      window.removeEventListener(INTERNAL_AGENT_REGISTRY_CHANGED_EVENT, refreshAgents);
    };
  }, [activeWorkspaceCode, toast]);

  useEffect(() => {
    const sessionScopeKey = `${activeWorkspaceCode}:${composerSessionCode}`;
    const manualOverride = manualAgentOverrideRef.current?.sessionKey === sessionScopeKey
      ? manualAgentOverrideRef.current.agentCode
      : null;
    if (manualOverride && chatAgents.some((agent) => agent.agentCode === manualOverride)) {
      setSelectedAgentCode((current) => (current === manualOverride ? current : manualOverride));
      return;
    }

    const sessionAgentCode = activeSession?.agentCode ?? mainChatAgentOption.agentCode;
    const identity = `${sessionScopeKey}:${activeSession?.agentCode ? sessionAgentCode : ""}`;
    const shouldSync = agentSelectionSessionRef.current !== identity
      && chatAgents.some((agent) => agent.agentCode === sessionAgentCode);
    if (shouldSync) agentSelectionSessionRef.current = identity;
    setSelectedAgentCode((current) => shouldSync ? sessionAgentCode
      : current && chatAgents.some((agent) => agent.agentCode === current)
        ? current : mainChatAgentOption.agentCode);
  }, [activeWorkspaceCode, activeSession?.agentCode, composerSessionCode, chatAgents]);

  useEffect(() => {
    const sessionCode = composerSessionCode;
    const sessionAgentCode = (selectedAgentCode || activeSession?.agentCode || mainChatAgentOption.agentCode).toLowerCase();
    const selectionKey = sessionCode ? sessionModelSelectionKey(sessionCode, sessionAgentCode) : "";
    const switchedSession = modelSelectionSessionRef.current !== sessionCode;

    if (switchedSession) {
      modelSelectionSessionRef.current = sessionCode;
      const persistedOptionCode = selectionKey ? sessionModelSelections[selectionKey] : "";
      const defaultModel = defaultChatModelOption(agentScopedModels);
      const restoredOptionCode = persistedOptionCode && agentScopedModels.some((model) => model.optionCode === persistedOptionCode)
        ? persistedOptionCode
        : (defaultModel?.optionCode ?? "");
      setSelectedModelCode(restoredOptionCode);
      return;
    }

    setSelectedModelCode((current) => {
      if (current && agentScopedModels.some((model) => model.optionCode === current)) {
        return current;
      }
      const persistedOptionCode = selectionKey ? sessionModelSelections[selectionKey] : "";
      if (persistedOptionCode && agentScopedModels.some((model) => model.optionCode === persistedOptionCode)) {
        return persistedOptionCode;
      }
      return defaultChatModelOption(agentScopedModels)?.optionCode ?? "";
    });
  }, [activeSession?.agentCode, composerSessionCode, agentScopedModels, chatModels, selectedAgentCode, sessionModelSelections]);

  useEffect(() => {
    const sessionCode = activeSession?.sessionCode;
    if (!sessionCode || !selectedModelCode) return;
    const targetAgentCode = selectedAgentCode || activeSession.agentCode || mainChatAgentOption.agentCode;
    if (!agentScopedModels.some((model) => model.optionCode === selectedModelCode)) return;
    const selectionKey = sessionModelSelectionKey(sessionCode, targetAgentCode);
    setSessionModelSelections((current) => (
      current[selectionKey] === selectedModelCode
        ? current
        : {
          ...current,
          [selectionKey]: selectedModelCode,
        }
    ));
  }, [
    activeSession?.agentCode,
    activeSession?.sessionCode,
    agentScopedModels,
    selectedAgentCode,
    selectedModelCode,
  ]);

  useEffect(() => {
    writeChatSessionModelSelections(sessionModelSelections);
  }, [sessionModelSelections]);

  useEffect(() => {
    setSelectedReasoningEffort(null);
  }, [composerSessionCode, selectedModel?.optionCode, selectedMainAgentModel?.optionCode]);

  useEffect(() => {
    if (
      selectedReasoningEffort &&
      !selectedReasoningEffortOptions.some((option) => option.value === selectedReasoningEffort)
    ) {
      setSelectedReasoningEffort(null);
    }
  }, [selectedReasoningEffort, selectedReasoningEffortOptions]);

  useEffect(() => {
    if (isDraft || requestedSessionCode || requestedSourceTab || activeSessionCode) return;
    const defaultSession = firstSessionForSourceTab(sessionGroups, defaultChatSessionSourceTab);
    if (defaultSession) {
      setActiveSessionCode(defaultSession.sessionCode);
      selectSourceTab(defaultChatSessionSourceTab);
      replaceChatSearchParams((next) => {
        next.set("sessionCode", defaultSession.sessionCode);
      });
    }
  }, [
    activeSessionCode,
    isDraft,
    replaceChatSearchParams,
    requestedSessionCode,
    requestedSourceTab,
    sessionGroups,
  ]);

  useEffect(() => {
    activeSessionCodeRef.current = activeSessionCode;
  }, [activeSessionCode]);

  useEffect(() => {
    const htmlElement = document.documentElement;
    const bodyElement = document.body;

    htmlElement.classList.add("tron-chat-scroll-lock");
    bodyElement.classList.add("tron-chat-scroll-lock");

    return () => {
      htmlElement.classList.remove("tron-chat-scroll-lock");
      bodyElement.classList.remove("tron-chat-scroll-lock");
    };
  }, []);

  const [overviewOpen, setOverviewOpen] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem("tron.chat.overview-panel.open");
      if (saved === "true") return true;
      if (saved === "false") return false;
    } catch {
      /* optional preference */
    }
    return typeof window !== "undefined" ? window.innerWidth >= 1024 : true;
  });
  const toggleOverviewPanel = useCallback(() => {
    setOverviewOpen((current) => {
      const next = !current;
      try {
        localStorage.setItem("tron.chat.overview-panel.open", String(next));
      } catch {
        /* optional preference */
      }
      return next;
    });
  }, []);
  const setOverviewPanelOpen = useCallback((next: boolean) => {
    setOverviewOpen(next);
    try {
      localStorage.setItem("tron.chat.overview-panel.open", String(next));
    } catch {
      /* optional preference */
    }
  }, []);
  const [planTabOpenSessions, setPlanTabOpenSessions] = useState<Record<string, boolean>>({});
  const pendingPlanTabSessionRef = useRef<string | null>(null);
  const openPlanDetail = useCallback(() => {
    if (!activeSession?.sessionCode) return;
    const sessionCode = activeSession.sessionCode;
    pendingPlanTabSessionRef.current = sessionCode;
    setPlanTabOpenSessions((current) => (current[sessionCode] ? current : { ...current, [sessionCode]: true }));
    const targetPanelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
    useFileTabsStore.getState().setActiveFileTab(null, targetPanelId);
    tabPanelRegistry.setRightPanelActiveKey(targetPanelId, "plan");
    openRightSidebar();
  }, [activeSession?.sessionCode, openRightSidebar, scopeTabId, tabPanelRegistry]);
  const handleRuntimeProcessError = useStableCallback((message: string) => {
    toast.error(message);
  });
  const runtimeProcesses = useSessionRuntimeProcesses({
    sessionCode: activeSession?.sessionCode,
    runActive: currentSessionRunActive,
    panelOpen: overviewOpen,
    onError: handleRuntimeProcessError,
  });

  const contextAguiEvents = useMemo<TranscriptAguiEvent[]>(() => (
    mergeTranscriptAguiEvents<TranscriptAguiEvent>(aguiEvents, aguiProtocolEvents)
  ), [aguiEvents, aguiProtocolEvents]);
  const handleCreateCompactionForRightPanel = useStableCallback(handleCreateCompaction);
  const workspaceGoalRunning = Boolean(activeGoal?.goal.status === "ACTIVE" && currentSessionRunActive);
  const activeRightPanelSnapshot = useMemo<ChatRightPanelSnapshot | null>(() => {
    if (!activeSession) return null;

    return {
      compactionBusy: compactingSessionCode === activeSession.sessionCode,
      contextEvents: contextAguiEvents,
      goal: activeGoal,
      goalBusy: goalActionSessionCode === activeSession.sessionCode || compactingSessionCode === activeSession.sessionCode,
      goalStatus,
      latestCompaction,
      latestCompactionStatus,
      latestRequestEstimate: null,
      latestUsageAudit: null,
      messages: visibleMessages,
      model: selectedMainAgentModel,
      running: currentSessionRunActive,
      selectedModel,
      session: activeSession,
      workspaceGoalRunning,
    };
  }, [
    activeSession,
    activeGoal,
    compactingSessionCode,
    contextAguiEvents,
    goalActionSessionCode,
    goalStatus,
    latestCompaction,
    latestCompactionStatus,
    currentSessionRunActive,
    selectedMainAgentModel,
    selectedModel,
    visibleMessages,
    workspaceGoalRunning,
  ]);

  useEffect(() => {
    if (!activeRightPanelSnapshot) return;
    const sessionCode = activeRightPanelSnapshot.session.sessionCode;
    setRightPanelSnapshots((current) => (
      current[sessionCode] === activeRightPanelSnapshot
        ? current
        : { ...current, [sessionCode]: activeRightPanelSnapshot }
    ));
  }, [activeRightPanelSnapshot]);

  // Discover summaries while either panel is open, including before the tab exists.
  // The panel consumes this same result instead of starting a second polling loop.
  const subagents = useChatSubagents(
    activeSession?.sessionCode ?? "",
    activeSession?.workspaceCode ?? "",
    tabVisible && (contextPanelOpen || overviewOpen) && Boolean(activeSession?.workspaceCode),
  );
  const [subagentSelection, setSubagentSelection] = useState<{ sessionCode: string; runId: string } | null>(null);
  const openSubagent = useCallback((runId: string) => {
    if (!activeSession) return;
    const panelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
    setSubagentSelection({ sessionCode: activeSession.sessionCode, runId });
    useFileTabsStore.getState().setActiveFileTab(null, panelId);
    tabPanelRegistry.setRightPanelActiveKey(panelId, "subagents");
    openRightSidebar();
  }, [activeSession, openRightSidebar, scopeTabId, tabPanelRegistry]);
  const [selectedBackgroundCommands, setSelectedBackgroundCommands] = useState<Record<string, { sessionCode: string; taskId: string; source?: "command" | "terminal" }>>({});
  const pendingCommandTabSessionRef = useRef<string | null>(null);
  const panelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
  const commandLogVisible = Boolean(tabVisible && contextPanelOpen && tabPanelRegistry.getRightPanelActiveKey(panelId) === "commands");
  useEffect(() => {
    const onOpen = (event: Event) => {
      const detail = (event as CustomEvent<{ sessionCode: string; taskId: string; source?: "command" | "terminal" }>).detail;
      if (!detail?.sessionCode || !detail.taskId) return;
      pendingCommandTabSessionRef.current = detail.sessionCode;
      setSelectedBackgroundCommands((current) => ({ ...current, [detail.sessionCode]: detail }));
      const panelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
      useFileTabsStore.getState().setActiveFileTab(null, panelId);
      openRightSidebar();
    };
    window.addEventListener("tron:open-background-command", onOpen);
    return () => window.removeEventListener("tron:open-background-command", onOpen);
  }, [openRightSidebar, scopeTabId, tabPanelRegistry]);
  const rightPanelTabs = useMemo<EditableTab[]>(() => {
    const snapshot = rightPanelSnapshots[activeSession?.sessionCode ?? ""];
    if (!snapshot) return [];
    const tabs: EditableTab[] = [];
    if (selectedAgent?.kind !== "system") {
      tabs.push({ key: "context", label: t("chat.shortTermMemory.shortTermMemoryTab"), closable: false, children: <ChatSessionContextPanel snapshot={snapshot} onCreateCompaction={handleCreateCompactionForRightPanel} /> });
    }
    if (planTabOpenSessions[snapshot.session.sessionCode]) {
      tabs.push({
        key: "plan",
        label: t("chat.management.planArtifacts.planTab"),
        closable: true,
        children: (
          <ChatSessionPlanPanel
            key={snapshot.session.sessionCode}
            plan={sessionPlan}
            planLoading={sessionPlanLoading}
            planError={sessionPlanError}
            planMode={planMode}
            approving={planApproving}
            approveDisabled={!selectedModel?.enabled || creatingSession}
            onApprovePlan={approvePlanReview}
            onReloadPlan={reloadSessionPlan}
          />
        ),
      });
    }
    if (snapshot.session.workspaceCode && subagents.items.length > 0) {
      tabs.push({ key: "subagents", label: t("chat.subagents.title"), closable: false, children: <ChatSubagentsPanel key={snapshot.session.sessionCode} sessionCode={snapshot.session.sessionCode} workspaceCode={snapshot.session.workspaceCode} data={subagents} selectionRequest={subagentSelection} workRailLabels={workRailLabels} historyLabels={historyLabels} /> });
    }
    if (selectedBackgroundCommands[snapshot.session.sessionCode]) {
      const command = selectedBackgroundCommands[snapshot.session.sessionCode];
      const matchedCommand = runtimeProcesses.commands.find((item) => item.taskId === command.taskId);
      tabs.push({ key: "commands", label: t("chat.overview.backgroundTasks"), closable: true, children: <BackgroundCommandLog sessionCode={snapshot.session.sessionCode} taskId={command.source !== "terminal" ? command.taskId : ""} terminalId={command.source === "terminal" ? command.taskId : ""} commandText={matchedCommand?.command} visible={commandLogVisible} /> });
    }
    return tabs;
  }, [activeSession?.sessionCode, approvePlanReview, creatingSession, handleCreateCompactionForRightPanel, planApproving, planMode, planTabOpenSessions, reloadSessionPlan, rightPanelSnapshots, selectedAgent?.kind, selectedModel?.enabled, sessionPlan, sessionPlanError, sessionPlanLoading, subagents, subagentSelection, workRailLabels, historyLabels, selectedBackgroundCommands, runtimeProcesses.commands, commandLogVisible, t]);
  const downloadPendingAttachment = useCallback(
    (attachment: ChatMessageAttachment) => {
      const file = draftResources.file(attachment);
      if (file) return Promise.resolve(file);
      if (!activeSession) return Promise.reject(new Error("No active chat session"));
      return downloadChatSessionAttachment(activeSession, attachment).then((response) => response.blob);
    },
    [activeSession, draftResources],
  );
  const transcriptWorkReplayOptions = useMemo(() => ({
    recentTurnLimit: aguiWorkReplayPreferences.recentTurnLimit,
  }), [aguiWorkReplayPreferences.recentTurnLimit]);
  const transcriptFooterAddon = useMemo(() => (
    <fieldset disabled={compactingSessionCode === activeSession?.sessionCode} className="m-0 flex min-w-0 max-w-full flex-wrap items-center gap-1 border-0 p-0">
        <input
          className="hidden"
          ref={attachmentFileInputRef}
          type="file"
          onChange={(event) => { void handleAttachmentFileInputChange(event); }}
        />
        <ChatAttachmentButton
          disabled={(!activeSession && !isDraft) || creatingSession}
          uploading={attachmentUploadPending}
          onClick={() => attachmentFileInputRef.current?.click()}
        />
        {(selectedAgent?.kind !== "system" || activeGoal?.goal.status === "ACTIVE") && (
          <ChatExecutionModeSelector
            value={executionMode}
            planMode={planMode}
            onExitPlan={() => { void setPlanning(false, isDraft ? undefined : activeSession?.sessionCode); }}
            disabled={(!activeSession && !isDraft) || activeSession?.status === "ARCHIVED" || creatingSession || savingExecutionMode || activeGoal?.goal.status === "ACTIVE"}
            onChange={(mode) => { void changeExecutionMode(mode); }}
          />
        )}
        <ChatModelEffortSelector
          defaultEffort={selectedModelDefaultReasoningEffort}
          disabled={selectedAgent?.kind === "system"
            ? false
            : (modelsLoading || (agentScopedModels.length === 0 && !showInternalModelSetupNotice))}
          effort={selectedReasoningEffort}
          effortOptions={selectedReasoningEffortOptions}
          emptyLabel={modelEmptyLabel}
          loading={modelsLoading || (selectedAgent?.kind === "system" && systemModelsRefreshingCode === selectedAgent.agentCode)}
          models={agentScopedModels}
          onConfigureModels={showInternalModelSetupNotice
            ? () => navigateToModelSetup(
              readiness?.status === "NO_PROVIDER"
                ? "/settings/model-providers/new"
                : "/settings/model-providers",
            )
            : undefined}
          onOpenChange={handleModelSelectorOpenChange}
          onRefreshModels={selectedAgent?.kind === "system"
            ? () => { void ensureSystemAgentModels(selectedAgent.agentCode, true); }
            : undefined}
          onSelectEffort={setSelectedReasoningEffort}
          onSelectModel={handleModelSelect}
          refreshingModels={Boolean(selectedAgent?.kind === "system" && systemModelsRefreshingCode === selectedAgent.agentCode)}
          selectedModelCode={selectedModelCode}
        />
    </fieldset>
  ), [
    compactingSessionCode,
    agentScopedModels,
    agentSelectionLocked,
    agentsLoading,
    activeSession,
    isDraft,
    creatingSession,
    executionMode,
    planMode,
    setPlanning,
    savingExecutionMode,
    activeGoal?.goal.status,
    changeExecutionMode,
    attachmentUploadPending,
    chatAgents,
    handleAttachmentFileInputChange,
    modelEmptyLabel,
    modelsLoading,
    selectedAgentCode,
    selectedModelCode,
    selectedModelDefaultReasoningEffort,
    selectedReasoningEffort,
    selectedReasoningEffortOptions,
    showInternalModelSetupNotice,
    systemModelsRefreshingCode,
    navigateToModelSetup,
    readiness?.status,
    t,
  ]);
  const formatAnnotationCount = useCallback(
    (count: number) => t("chat.attachments.annotationCount", { count }),
    [t],
  );
  const attachmentLabels = useMemo<ChatAttachmentLabels>(() => ({
    annotationPreview: t("chat.attachments.annotationPreview"),
    attachments: t("chat.attachments.attachments"),
  }), [i18n.language, t]);

  const overviewTopbarActions = useMemo(() => {
    if (!activeSession) return null;
    const hasActivity = runtimeProcesses.totalRunningCount > 0 || workspaceGoalRunning;
    return (
      <Button
        className="tron-shell-tool relative"
        size="icon"
        type="button"
        variant={overviewOpen ? "secondary" : "ghost"}
        aria-label={t("chat.overview.toggle")}
        aria-expanded={overviewOpen}
        aria-pressed={overviewOpen}
        title={t("chat.overview.toggle")}
        onClick={toggleOverviewPanel}
      >
        <FileText size={17} aria-hidden="true" />
        {hasActivity ? (
          <span
            className="absolute right-1.5 top-1.5 size-2 rounded-full bg-emerald-500 ring-2 ring-[var(--color-surface)]"
            aria-hidden="true"
          />
        ) : null}
      </Button>
    );
  }, [activeSession, overviewOpen, runtimeProcesses.totalRunningCount, t, toggleOverviewPanel, workspaceGoalRunning]);

  const handleRightPanelTabClose = useStableCallback((key: string) => {
    if (!activeSession) return;
    if (key === "plan") {
      setPlanTabOpenSessions((current) => {
        if (!current[activeSession.sessionCode]) return current;
        const next = { ...current };
        delete next[activeSession.sessionCode];
        return next;
      });
      return;
    }
    if (key !== "commands") return;
    setSelectedBackgroundCommands((current) => {
      const next = { ...current };
      delete next[activeSession.sessionCode];
      return next;
    });
  });

  useTabPanelConfig({
    onPageInspectionConfirm: handleInspectionConfirmForRightPanel,
    onRightPanelTabClose: handleRightPanelTabClose,
    rightPanelTabs,
    rightPanelBrowserOnly: false,
    rightPanelDefaultFileRoot,
    rightPanelLabel: t("chat.shortTermMemory.shortTermMemoryTab"),
    topbarActions: overviewTopbarActions,
  });

  useEffect(() => {
    if (!pendingCommandTabSessionRef.current || pendingCommandTabSessionRef.current !== activeSession?.sessionCode) return;
    if (!rightPanelTabs.some((tab) => tab.key === "commands")) return;
    pendingCommandTabSessionRef.current = null;
    const targetPanelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
    tabPanelRegistry.setRightPanelActiveKey(targetPanelId, "commands");
  }, [activeSession?.sessionCode, rightPanelTabs, scopeTabId, selectedBackgroundCommands, tabPanelRegistry]);

  useEffect(() => {
    if (!pendingPlanTabSessionRef.current || pendingPlanTabSessionRef.current !== activeSession?.sessionCode) return;
    if (!rightPanelTabs.some((tab) => tab.key === "plan")) return;
    pendingPlanTabSessionRef.current = null;
    const targetPanelId = panelTabId(scopeTabId, useTabStore.getState().workspaceCode);
    tabPanelRegistry.setRightPanelActiveKey(targetPanelId, "plan");
  }, [activeSession?.sessionCode, rightPanelTabs, scopeTabId, tabPanelRegistry]);

  const ensureSystemAgentModels = useCallback(async (agentCode: string, force: boolean) => {
    if (!activeWorkspaceCode) return;
    const target = chatAgents.find((agent) => agent.agentCode === agentCode);
    if (!target || target.kind !== "system") return;
    if (!force && target.modelCacheState === "READY" && target.models.length > 0) return;
    if (systemModelsInFlightRef.current.has(agentCode)) return;
    if (force) {
      autoEnsuredSystemAgentsRef.current.add(`${activeWorkspaceCode}:${agentCode}`);
    }
    systemModelsInFlightRef.current.add(agentCode);
    setSystemModelsRefreshingCode(agentCode);
    try {
      const result = getServiceDataSource("agent") === "api"
        ? await refreshWorkspaceSystemAgentModels(activeWorkspaceCode, agentCode, force)
        : refreshWorkspaceSystemAgentModelsMock(activeWorkspaceCode, agentCode);
      const updated = result.agent;
      const baseCode = updated.baseAgentCode ?? updated.agentCode;
      setChatAgents((current) => current.map((agent) => {
        if (agent.kind !== "system") return agent;
        if (agent.agentCode === updated.agentCode) {
          return {
            ...agent,
            models: updated.models,
            modelCacheState: updated.modelCacheState ?? "READY",
          };
        }
        if ((agent.baseAgentCode ?? agent.agentCode) === baseCode && !agent.baseAgentCode && !updated.baseAgentCode) {
          return {
            ...agent,
            models: updated.models,
            modelCacheState: updated.modelCacheState ?? "READY",
          };
        }
        return agent;
      }));
      if (result.refreshError) {
        toast.error(result.refreshError);
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.management.modelSelector.refreshModelsFailed"));
    } finally {
      systemModelsInFlightRef.current.delete(agentCode);
      setSystemModelsRefreshingCode((current) => (current === agentCode ? "" : current));
    }
  }, [activeWorkspaceCode, chatAgents, t, toast]);

  useEffect(() => {
    autoEnsuredSystemAgentsRef.current.clear();
  }, [activeWorkspaceCode]);

  useEffect(() => {
    if (!activeWorkspaceCode || !selectedAgent || selectedAgent.kind !== "system") return;
    if (selectedAgent.modelCacheState === "READY" && selectedAgent.models.length > 0) return;
    const ensureKey = `${activeWorkspaceCode}:${selectedAgent.agentCode}`;
    if (autoEnsuredSystemAgentsRef.current.has(ensureKey)) return;
    autoEnsuredSystemAgentsRef.current.add(ensureKey);
    void ensureSystemAgentModels(selectedAgent.agentCode, false);
  }, [activeWorkspaceCode, ensureSystemAgentModels, selectedAgent]);

  function handleModelSelectorOpenChange(open: boolean) {
    if (!open || !selectedAgent || selectedAgent.kind !== "system") return;
    if (selectedAgent.modelCacheState !== "READY" || selectedAgent.models.length === 0) {
      void ensureSystemAgentModels(selectedAgent.agentCode, false);
    }
  }

  function handleAgentSelect(agentCode: string) {
    manualAgentOverrideRef.current = {
      sessionKey: `${activeWorkspaceCode}:${composerSessionCode}`,
      agentCode,
    };
    setSelectedAgentCode(agentCode);
    const targetAgent = chatAgents.find((agent) => agent.agentCode === agentCode);
    if (targetAgent?.kind === "system" && (targetAgent.modelCacheState !== "READY" || targetAgent.models.length === 0)) {
      void ensureSystemAgentModels(agentCode, false);
    }
    if (!activeSession) return;
    const nextSession = {
      ...activeSession,
      agentCode,
    };
    setSessionGroups((current) => replaceSession(current, nextSession));
    window.dispatchEvent(new CustomEvent("tron:chat-session-updated", {
      detail: { session: nextSession },
    }));
  }

  function handleModelSelect(optionCode: string) {
    setSelectedModelCode(optionCode);
    const selectedOption = agentScopedModels.find((model) => model.optionCode === optionCode) ?? null;
    const nextAgentCode = inferChatAgentCodeFromModel(selectedOption, selectedAgentCode || mainChatAgentOption.agentCode);
    if (nextAgentCode !== selectedAgentCode) {
      manualAgentOverrideRef.current = {
        sessionKey: `${activeWorkspaceCode}:${composerSessionCode}`,
        agentCode: nextAgentCode,
      };
    }
    setSelectedAgentCode((current) => (current === nextAgentCode ? current : nextAgentCode));
    if (activeSession) {
      const nextSession = {
        ...activeSession,
        agentCode: nextAgentCode,
      };
      setSessionGroups((current) => replaceSession(current, nextSession));
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", {
        detail: { session: nextSession },
      }));
    }
    const sessionCode = activeSession?.sessionCode;
    if (!sessionCode) return;
    const selectionKey = sessionModelSelectionKey(sessionCode, nextAgentCode);
    setSessionModelSelections((current) => (
      current[selectionKey] === optionCode
        ? current
        : {
          ...current,
          [selectionKey]: optionCode,
        }
    ));
  }

  async function handleCreateCompaction() {
    if (!activeSession || sending) return;
    await submitterRef.current?.submit({ content: "/compact" });
  }

  async function runGoalAction(action: () => Promise<unknown>, successMessage: string) {
    if (!activeSession || goalActionInFlight.current) return false;
    goalActionInFlight.current = true;
    const sessionCode = activeSession.sessionCode;
    setGoalActionSessionCode(sessionCode);
    try {
      await action();
      setShortTermMemoryRefreshKey((current) => current + 1);
      setActiveChatDataRefreshKey((current) => current + 1);
      toast.success(successMessage, {
        title: t("chat.shortTermMemory.messages.goalUpdatedTitle"),
      });
      return true;
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.shortTermMemory.messages.goalFailed"), {
        title: t("chat.shortTermMemory.messages.goalFailedTitle"),
      });
      return false;
    } finally {
      goalActionInFlight.current = false;
      setGoalActionSessionCode("");
    }
  }

  async function handleUpdateGoal(input: UpdateChatSessionGoalInput) {
    return runGoalAction(
      () => updateChatSessionGoal(input),
      t("chat.shortTermMemory.messages.goalSaved"),
    );
  }

  async function handleCreateGoal(input: SetChatSessionGoalInput, showWorkspace = true) {
    if (sending) return false;
    if (!selectedModel) {
      toastManager.add({
        type: "warning",
        title: t("chat.management.toasts.modelRequiredTitle"),
        description: t("chat.management.toasts.selectModelFirst"),
        actionProps: { children: t("modelProviders.titles.providers"), onClick: () => navigate("/settings/model-providers") },
      });
      return false;
    }
    const created = await runGoalAction(
      () => setChatSessionGoal(input),
      t("chat.shortTermMemory.messages.goalSet"),
    );
    if (created) {
      if (showWorkspace) setOverviewPanelOpen(true);
      await submitterRef.current?.submit({ content: input.objective });
    }
    return created;
  }

  async function handlePauseGoal(input: ChatSessionGoalCommand) {
    return runGoalAction(
      () => pauseChatSessionGoal(input),
      t("chat.shortTermMemory.messages.goalPaused"),
    );
  }

  async function handleResumeGoal(input: ChatSessionGoalCommand) {
    if (!activeSession || goalActionInFlight.current) return false;
    if (!selectedModel) {
      toastManager.add({
        type: "warning",
        title: t("chat.management.toasts.modelRequiredTitle"),
        description: t("chat.management.toasts.selectModelFirst"),
        actionProps: { children: t("modelProviders.titles.providers"), onClick: () => navigate("/settings/model-providers") },
      });
      return false;
    }
    goalActionInFlight.current = true;
    setGoalActionSessionCode(input.sessionCode);
    try {
      const result = await resumeChatSessionGoal({
        ...input,
        expectedRevision: activeGoal?.goal.revision,
        agentCode: effectiveAgentCode,
        modelSelection: selectedModel.source === "system-agent" ? undefined : selectedModel.modelSelection,
        systemModelId: selectedModel.source === "system-agent" ? selectedModel.modelName : undefined,
        reasoningEffort: selectedReasoningEffort,
      });
      setShortTermMemoryRefreshKey((current) => current + 1);
      setActiveChatDataRefreshKey((current) => current + 1);
      if (!sending) {
        // Reload durable history and attach to the backend-owned run/interaction.
        setGoalResumeReloads((current) => ({ ...current, [input.sessionCode]: (current[input.sessionCode] ?? 0) + 1 }));
      }
      toast.info(t(`chat.shortTermMemory.resumeResults.${result.disposition}`));
      return true;
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.shortTermMemory.messages.goalFailed"));
      return false;
    } finally {
      goalActionInFlight.current = false;
      setGoalActionSessionCode("");
    }
  }

  async function handleCancelGoal(input: ChatSessionGoalCommand) {
    return runGoalAction(
      () => cancelChatSessionGoal(input),
      t("chat.shortTermMemory.messages.goalCancelled"),
    );
  }

  async function handleClearGoal(input: ChatSessionGoalCommand) {
    return runGoalAction(
      () => clearChatSessionGoal(input),
      t("chat.shortTermMemory.messages.goalCleared"),
    );
  }

  return (
    <AgentTerminalSessionContext.Provider value={activeSession?.sessionCode ?? activeSessionCode}>
    <div className="relative z-0 flex h-full min-h-0 min-w-0 overflow-hidden overscroll-none bg-[var(--color-elevated-surface)]">
      <main className="flex min-h-0 min-w-0 flex-1 flex-col">
        {activeSession || isDraft ? (
          <AgentChatWindow
            key={`${composerSessionCode}:${goalResumeReloads[activeSession?.sessionCode ?? ""] ?? 0}`}
              className="tron-session-detail-chat"
            speechScope={requestedSessionCode || requestedDraftCode || activeSession?.sessionCode}
            agentIdentity={selectedAgent?.kind === "system"
              ? { agentCode: selectedAgent.agentCode, name: selectedAgent.name } : undefined}
            allowDraftSession={isDraft}
            agentReplyEffect={agentReplyEffect}
            agentReplySpeed={agentReplySpeed}
            adapter={chatRuntimeAdapter}
            attachmentLabels={attachmentLabels}
            attachmentDownloader={downloadPendingAttachment}
            autoFocusComposer={shouldAutoFocusChatComposer()}
            composerRef={composerRef}
            submitterRef={submitterRef}
            onPlanSelect={selectPlan}
            onPlanCommand={runPlanCommand}
            onBranchMessage={handleBranchMessage}
            config={{
              agentCode: effectiveAgentCode,
              disabledInput: creatingSession || savingExecutionMode || !selectedModel?.enabled,
              floating: false,
              inputPlaceholder: t("chat.management.composer.inputPlaceholder"),
              showAgui: true,
              storageKey: "tron.chat.management.runtime",
              title: activeSession?.title ?? t("shell:chatSidebar.newChat"),
              userInputLabels,
              workRailLabels,
              historyLabels,
              workspaceCode: activeWorkspaceCode,
            }}
            createSendInput={createRuntimeSendInput}
            currentUserDisplayName={currentUserDisplayName}
            debugOptions={transcriptWorkReplayOptions}
            formatAnnotationCount={formatAnnotationCount}
            draft={composer}
            initialSession={activeSession ?? null}
            onDraftChange={setComposer}
            onPendingAttachmentsChange={setPendingAttachments}
            onPasteAttachment={handleAttachmentFile}
            onRunStateChange={handleRuntimeRunStateChange}
            onSessionChange={handleRuntimeSessionChange}
            pendingAttachments={pendingAttachments}
            showAttachmentControl={false}
            showHeader={false}
            composerTop={<>
              {showInternalModelSetupNotice && readiness ? (
                <ModelSetupGuideNotice
                  readiness={readiness}
                  variant="composer"
                  hasAvailableSystemAgent={hasAvailableSystemAgent}
                />
              ) : null}
              {planReviewVisible && sessionPlan ? <ChatPlanReviewCard
                plan={sessionPlan}
                approving={planApproving}
                approveDisabled={!selectedModel?.enabled || creatingSession}
                onOpenDetail={openPlanDetail}
                onApprove={() => { void approvePlanReview(); }}
              /> : null}
            </>}
            composerSelectors={
              <fieldset disabled={compactingSessionCode === activeSession?.sessionCode}
              className="m-0 flex min-w-0 flex-wrap items-center gap-1 border-0 p-0">
              {(isDraft || supportsWorkingDirectory(activeSession?.sourceType)) ? <ChatWorkingDirectoryControl
              session={activeSession} workspaceCode={activeWorkspaceCode} draftProjectCode={draftProjectCode} draftDirectoryCode={draftDirectoryCode}
              draftSelection={draftDirectorySelection} disabled={creatingSession || currentSessionRunActive}
              onDraftSelection={(value) => setDraftDirectories((current) => ({ ...current, [requestedDraftCode]: value }))}
              /> : null}
              <div className="min-w-0 max-w-[12rem]">
                <ChatAgentSelector locked={agentSelectionLocked} loading={agentsLoading}
                  agents={chatAgents} selectedAgentCode={selectedAgentCode} onSelect={handleAgentSelect} />
              </div>
            </fieldset>
            }
            footerAddon={transcriptFooterAddon}
            renderMarkdownLink={({ href, children }) => (
              <MarkdownLink
                href={href}
                onOpenInternal={openMarkdownInternalLink}
                onOpenExternal={openMarkdownExternalLink}
              >
                {children}
              </MarkdownLink>
            )}
          />
        ) : null}
      </main>
      {activeSession ? (
        <ChatSessionOverviewPanel
          open={overviewOpen}
          onClose={() => setOverviewPanelOpen(false)}
          session={activeSession}
          agentCode={effectiveAgentCode}
          workspaceCode={activeWorkspaceCode}
          runActive={currentSessionRunActive}
          goal={activeGoal}
          goalBusy={goalActionSessionCode === activeSession.sessionCode || compactingSessionCode === activeSession.sessionCode}
          goalStatus={goalStatus}
          plan={sessionPlan}
          planLoading={sessionPlanLoading}
          planError={sessionPlanError}
          artifacts={sessionArtifacts}
          artifactsLoading={sessionArtifactsLoading}
          artifactsError={sessionArtifactsError}
          onOpenPlanDetail={openPlanDetail}
          onPreviewArtifact={openArtifactPreview}
          onSaveArtifact={saveArtifact}
          onReloadPlan={reloadSessionPlan}
          onReloadArtifacts={reloadSessionArtifacts}
          runtimeProcesses={runtimeProcesses}
          subagents={subagents}
          onOpenSubagent={openSubagent}
          onCancelGoal={handleCancelGoal}
          onClearGoal={handleClearGoal}
          onCreateGoal={handleCreateGoal}
          onPauseGoal={handlePauseGoal}
          onResumeGoal={handleResumeGoal}
          onUpdateGoal={handleUpdateGoal}
        />
      ) : null}
      {artifactPreview ? (
        <ChatArtifactPreviewDialog
          open
          onOpenChange={(next) => { if (!next) setArtifactPreview(null); }}
          sessionCode={artifactPreview.sessionCode}
          workspaceCode={artifactPreview.workspaceCode}
          runCode={artifactPreview.runCode}
          item={artifactPreview.item}
        />
      ) : null}
    </div>
    </AgentTerminalSessionContext.Provider>
  );
}
