import { useComposerDisabled } from "@personai/agent-ui-composer-react";
import { cn } from "@/lib/utils";
import { defaultChatAnnotationLabels, zhChatAnnotationLabels } from "@personai/agent-ui-chat-core";
import { lazy, Suspense, useCallback, useEffect, useImperativeHandle, useMemo, useRef, useState, type Ref } from "react";
import { GitBranch, LayoutPanelLeft, LoaderCircle } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useLocation } from "react-router";
import { notificationQueryKey } from "@/domain/notification/api/notificationApi";
import { useChatWorkRailLabels, useChatHistoryLabels } from "../hooks/useChatWorkRailLabels";
import { ChatRuntimeWindow, type ChatRuntimeWindowProps, type ChatRuntimeSubmitter } from "@personai/agent-ui-chat-react";
import "@personai/agent-ui-chat-react/styles.css";
import type * as Ui from "@personai/agent-ui-chat-core";
import type { ChatAdapter, ChatClientConfig, ChatMessageAttachment, ChatRuntimeRunState, ChatSession, SendChatMessageInput } from "@tron/chat-core";
import { createAgentUiAdapter } from "@tron/chat-agent-ui-adapter";
import { fromUiAttachment, fromUiSession, toUiAttachment, toUiInput, toUiSession } from "@tron/chat-agent-ui-adapter";
import { createSessionChangeSubscriptionController } from "@/domain/chat/api/sessionChangeSubscription";
import { useChatInputSuggestions } from "@/domain/chat/hooks/useChatInputSuggestions";
import { useDeleteTurnConfirmation } from "../hooks/useDeleteTurnConfirmation";
import { useChatFeedback } from "@/domain/chat/hooks/useChatFeedback";
import { useAguiWorkReplayPreferences } from "@/domain/settings/model/aguiWorkReplayPreferences";
import { ChatComposerMetrics, composerMetricsKey } from "./ChatComposerMetrics";
import { OPEN_CHAT_A2UI_RESULT_EVENT, OPEN_CHAT_CONTEXT_EVENT } from "@/shared/lib/shellEvents";
import { useA2uiResultBridge } from "@/domain/chat/a2ui/resultBridge";
import { chatWorkspaceForSession } from "@/shared/api/chatWorkspaceScope";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useToast } from "@/components/ui/toast";
import { ChatArtifactPreviewDialog } from "./ChatArtifactPreviewDialog";
import "./AgentChatWindow.css";
import { SudoPasswordDialog } from "./SudoPasswordDialog";
import { ChatSpeechButton } from "./ChatSpeechButton";
import { useTabVisibility } from "@/components/editable-tabs";
import { ChatAttachmentButton } from "./ChatAttachmentButton";
import { SlotOutlet, resolveCapabilitySlotEntries, useCapabilitySlotEntries, type RouteInfo } from "@/domain/capability-ui";
import {
  capabilityPatchFromAttachEvent,
  composeComposerCapabilityContext,
  type CapabilityPageContextPatch,
} from "../capabilityPageContext";
import { isCapabilityChatWindowTarget, useCapabilityChatWindow } from "../hooks/useCapabilityChatWindow";
import { McpElicitationCard } from "./McpElicitationCard";
import { McpStepUpAuthCard } from "./McpStepUpAuthCard";
import { useMcpChatInteractions } from "../hooks/useMcpChatInteractions";
import {
  createLiveTerminalEventTracker,
  observeAgentTerminalEvent,
} from "../terminal/store";
import {
  createLiveActivityTracker,
  extractActivatedSkillsFromHistory,
  observeSessionActivityEvent,
  useSessionActivityStore,
} from "../overview/sessionActivityStore";

const ChatContextInspector = lazy(() => import("./ChatContextInspector").then(module => ({ default: module.ChatContextInspector })));

type MappedProps = "adapter" | "attachmentDownloader" | "submitterRef" | "config" | "initialSession" | "pendingAttachments" | "onPendingAttachmentsChange" | "onSessionChange" | "onRunStateChange" | "createSendInput";
export interface AgentChatSubmitter {
  submit(input: Pick<SendChatMessageInput, "content" | "attachments">, onStreamFailure?: () => void): Promise<boolean>;
  /** Insert host-provided text into the composer without sending. */
  insertDraft(text: string, mode?: "append" | "replace"): void;
}
export interface AgentChatWindowProps extends Omit<ChatRuntimeWindowProps, MappedProps> {
  composerSelectors?: React.ReactNode;
  className?: string;
  adapter: ChatAdapter;
  attachmentDownloader?: (attachment: ChatMessageAttachment) => Promise<Blob>;
  submitterRef?: Ref<AgentChatSubmitter>;
  agentIdentity?: { agentCode: string; name: string };
  speechScope?: string;
  config: ChatClientConfig;
  initialSession?: ChatSession | null;
  pendingAttachments?: ChatMessageAttachment[];
  onPendingAttachmentsChange?: (value: ChatMessageAttachment[]) => void;
  onSessionChange?: (value: ChatSession | null) => void;
  onRunStateChange?: (value: ChatRuntimeRunState) => void;
  createSendInput?: (session: ChatSession, content: string, attachments: ChatMessageAttachment[]) => SendChatMessageInput | null;
  /**
   * Hosts that expose plan mode pass this handler; others hide the `/plan`
   * command. `toggle` flips the mode for a bare `/plan`; `ensure` switches plan
   * mode on and reports whether the mode is ready before a described request is
   * sent.
   */
  onPlanSelect?: (exactEnter: boolean) => boolean;
  onPlanCommand?: (session: ChatSession, intent: "toggle" | "ensure", input?: Parameters<AgentChatSubmitter["submit"]>[0]) => Promise<boolean>;
  /**
   * Renders a branch action beside the built-in copy button. Hosts create the
   * branched conversation; the window only owns the affordance.
   */
  onBranchMessage?: (message: Pick<Ui.ChatMessage, "messageId" | "sessionId">) => void | Promise<void>;
}

const planCommandToken = "/plan";

/**
 * `/plan` is a host command that may sit anywhere in the composer text. It must
 * stand as its own token so paths such as `/plan.md`, `docs/plan`, or
 * `https://host/plan` stay literal, while Chinese descriptions typed right after
 * it (no space) still match.
 */
const planCommandPattern = /(^|[^A-Za-z0-9_./\\-])\/plan(?![A-Za-z0-9_./\\-])/i;

interface ExternalStatusNotice {
  status: "retry_scheduled" | "step_failed";
  message?: string;
  attempt?: number;
  retryAfterMs?: number;
}

function parseExternalStatusPayload(raw: string): ExternalStatusNotice | { clear: true } | null {
  let status = raw.trim();
  let detail: Record<string, unknown> | undefined;
  if (status.startsWith("{")) {
    try {
      const parsed = JSON.parse(status) as { status?: unknown; detail?: unknown };
      if (typeof parsed.status === "string") status = parsed.status;
      if (parsed.detail && typeof parsed.detail === "object") {
        detail = parsed.detail as Record<string, unknown>;
      }
    } catch {
      return null;
    }
  }
  if (status === "retry_scheduled" || status === "step_failed") {
    const message = typeof detail?.message === "string" && detail.message.trim()
      ? detail.message.trim()
      : typeof detail?.type === "string" && detail.type.trim()
        ? detail.type.trim()
        : undefined;
    return {
      status,
      message,
      attempt: typeof detail?.attempt === "number" ? detail.attempt : undefined,
      retryAfterMs: typeof detail?.retryAfterMs === "number" ? detail.retryAfterMs : undefined,
    };
  }
  if (status === "step_start" || status === "step_finish") {
    return { clear: true };
  }
  return null;
}

function extractPlanCommand(text: string): { content: string; requested: boolean } {
  const match = planCommandPattern.exec(text);
  if (!match) return { content: text, requested: false };
  const start = match.index + match[1].length;
  const before = text.slice(0, start);
  const after = text.slice(start + planCommandToken.length);
  const leading = /\s*$/.exec(before)?.[0] ?? "";
  const trailing = /^\s*/.exec(after)?.[0] ?? "";
  const left = before.slice(0, before.length - leading.length);
  const right = after.slice(trailing.length);
  // Keep one separator when text remains on both sides, preferring a line break.
  const separator = !left || !right ? "" : /\r|\n/.test(leading + trailing) ? "\n" : leading || trailing ? " " : "";
  return { content: `${left}${separator}${right}`.trim(), requested: true };
}

function ComposerControls({ children, disabled: extraDisabled }: { children: React.ReactNode; disabled?: boolean }) {
  const composerDisabled = useComposerDisabled();
  const disabled = composerDisabled || Boolean(extraDisabled);
  return <fieldset disabled={disabled} inert={disabled} className="m-0 flex min-w-0 max-w-full flex-wrap items-center gap-1 border-0 p-0">{children}</fieldset>;
}

/**
 * Locks capability composer actions together with the editor. `archived`
 * covers session states the composer context does not know about.
 */
function ComposerCapabilityActions({ route, archived }: { route: RouteInfo; archived: boolean }) {
  const composerDisabled = useComposerDisabled();
  const disabled = composerDisabled || archived;
  return (
    <fieldset
      disabled={disabled}
      inert={disabled}
      className="m-0 flex min-w-0 max-w-full flex-wrap items-center gap-1 border-0 p-0"
    >
      <SlotOutlet name="chat.composer.action" route={route} />
    </fieldset>
  );
}

/** Product context adapter only. Rendering, streaming, queues, stop and replay belong to Agent UI. */
export function AgentChatWindow({ className, adapter, attachmentDownloader, submitterRef, config, agentIdentity, speechScope, initialSession, pendingAttachments,
  onPendingAttachmentsChange, onSessionChange, onRunStateChange, createSendInput, onError, onInfo, onArtifactPreview, composerSelectors, footerAddon, draft: controlledDraft, onDraftChange, composerRef: hostComposerRef, onPlanSelect, onPlanCommand, onBranchMessage, ...props }: AgentChatWindowProps) {
  const feedback = useChatFeedback();
  const toast = useToast();
  const tabVisible = useTabVisibility();
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const [internalDraft, setInternalDraft] = useState("");
  const draft = controlledDraft ?? internalDraft;
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const changeDraft = useCallback((value: string) => {
    draftRef.current = value;
    if (controlledDraft === undefined) setInternalDraft(value);
    onDraftChange?.(value);
  }, [controlledDraft, onDraftChange]);
  const setComposerRef = useCallback((element: HTMLTextAreaElement | null) => {
    composerRef.current = element;
    if (typeof hostComposerRef === "function") return hostComposerRef(element);
    if (hostComposerRef) hostComposerRef.current = element;
  }, [hostComposerRef]);
  const appendTranscript = useCallback((text: string) => {
    if (!composerRef.current || composerRef.current.disabled) return;
    const current = draftRef.current;
    changeDraft(`${current}${current && !/\s$/.test(current) ? "\n" : ""}${text}`);
    composerRef.current?.focus();
  }, [changeDraft]);
  const runtimeSubmitterRef = useRef<ChatRuntimeSubmitter | null>(null);
  const capabilitySlotEntries = useCapabilitySlotEntries();
  const hasMessageActionEntries = capabilitySlotEntries.some((entry) =>
    entry.slot === "chat.message.action" && (entry.placement ?? "actions") === "actions");
  const hasMessageAddonEntries = capabilitySlotEntries.some((entry) =>
    entry.slot === "chat.message.action" && (entry.placement ?? "actions") === "addon");
  const [activeSessionCode, setActiveSessionCode] = useState<string | null>(initialSession?.sessionCode ?? null);
  const turnDeletion = useDeleteTurnConfirmation(activeSessionCode);
  const [activeSession, setActiveSession] = useState<ChatSession | null>(initialSession ?? null);
  // The composer (including capability composer actions) is locked while the
  // host disables input or the session is archived. Keep a ref for the native
  // window-event listeners, which must not re-subscribe on every render.
  const sessionArchived = activeSession?.status?.toUpperCase() === "ARCHIVED";
  const composerBlocked = Boolean(config.disabledInput) || sessionArchived;
  const composerBlockedRef = useRef(false);
  composerBlockedRef.current = composerBlocked;
  // Context attached by a `chat.composer.action` handler belongs to this
  // window only; a module-level slot let another chat tab consume it.
  const attachedCapabilityContextRef = useRef<CapabilityPageContextPatch | null>(null);
  const [artifactPreview, setArtifactPreview] = useState<{ sessionCode: string; workspaceCode: string; runCode: string; item: Ui.ChatArtifactItem } | null>(null);
  const initialSessionRef = useRef(initialSession);
  initialSessionRef.current = initialSession;
  const [contextOpen, setContextOpen] = useState(false);
  const wasRunActiveRef = useRef(false);
  const [metricsRunSessionCode, setMetricsRunSessionCode] = useState<string | null>(null);
  const [externalStatus, setExternalStatus] = useState<ExternalStatusNotice | null>(null);
  const chatVisible = tabVisible && (!config.floating || !props.windowState || (props.windowState.open && !props.windowState.collapsed));
  const location = useLocation();
  const capabilityRoute = useMemo<RouteInfo>(() => {
    const sessionCode = activeSession?.sessionCode ?? activeSessionCode ?? undefined;
    return {
      pathname: location.pathname,
      search: location.search,
      ...(sessionCode ? { sessionCode } : {}),
      ...(activeSession?.taskCode ? { taskCode: activeSession.taskCode } : {}),
    };
  }, [activeSession?.sessionCode, activeSession?.taskCode, activeSessionCode, location.pathname, location.search]);
  const capabilityWindowId = useCapabilityChatWindow(chatVisible, Boolean(config.floating));
  useEffect(() => {
    if (!chatVisible) return;
    const handleInsertDraft = (event: Event) => {
      if (event.defaultPrevented || !isCapabilityChatWindowTarget(capabilityWindowId)) return;
      if (composerBlockedRef.current) return;
      const detail = (event as CustomEvent<{ text?: unknown; mode?: unknown }>).detail;
      if (typeof detail?.text !== "string") return;
      const submitter = runtimeSubmitterRef.current;
      if (!submitter) return;
      event.preventDefault();
      submitter.insertDraft(detail.text, detail.mode === "replace" ? "replace" : "append");
    };
    const handleAttachContext = (event: Event) => {
      if (event.defaultPrevented || !isCapabilityChatWindowTarget(capabilityWindowId)) return;
      if (composerBlockedRef.current) return;
      const patch = capabilityPatchFromAttachEvent((event as CustomEvent<unknown>).detail);
      if (!patch) return;
      event.preventDefault();
      attachedCapabilityContextRef.current = patch;
    };
    window.addEventListener("tron:capability-insert-draft", handleInsertDraft);
    window.addEventListener("tron:capability-attach-context", handleAttachContext);
    return () => {
      window.removeEventListener("tron:capability-insert-draft", handleInsertDraft);
      window.removeEventListener("tron:capability-attach-context", handleAttachContext);
    };
  }, [capabilityWindowId, chatVisible]);
  const mcpInteractionSessionCode = activeSessionCode ?? initialSession?.sessionCode ?? null;
  const mcpInteractions = useMcpChatInteractions(mcpInteractionSessionCode);
  useEffect(() => {
    setActiveSessionCode(initialSession?.sessionCode ?? null);
    setActiveSession(initialSession ?? null);
    setContextOpen(false);
    setExternalStatus(null);
  }, [initialSession?.sessionCode]);
  const watchedSubmission = useRef<{ content: string; fail: () => void } | null>(null);
  useImperativeHandle(submitterRef, () => ({
    submit: async (input, onStreamFailure) => {
      const watch = onStreamFailure ? { content: input.content, fail: onStreamFailure } : null;
      if (watch) watchedSubmission.current = watch;
      try {
        return await (runtimeSubmitterRef.current?.submit({
          content: input.content, attachments: input.attachments?.map(toUiAttachment),
        }) ?? false);
      } finally {
        if (watchedSubmission.current === watch) watchedSubmission.current = null;
      }
    },
    insertDraft: (text, mode) => {
      if (composerBlockedRef.current) return;
      runtimeSubmitterRef.current?.insertDraft(text, mode);
    },
  }), []);
  const { preferences: workPreferences } = useAguiWorkReplayPreferences();
  const suggestionAssistantCode = activeSession?.ownerAssistantCode ?? initialSession?.ownerAssistantCode
    ?? (initialSession?.sourceCode?.startsWith("__assistant:") ? initialSession.sourceCode.slice("__assistant:".length) : undefined);
  const inputSuggestions = useChatInputSuggestions(config.agentCode, activeSessionCode ?? initialSession?.sessionCode,
    suggestionAssistantCode ?? undefined, config.workspaceCode ?? activeSession?.workspaceCode);
  // The server lists every internal command; only hosts that expose plan mode
  // keep `/plan` in the menu, so other composers never send it as chat content.
  const composerSuggestions = useMemo(() => {
    const commands = inputSuggestions.inputSuggestions ?? [];
    return { ...inputSuggestions, inputSuggestions: commands.flatMap((item) => {
      if (item.kind !== "command" || item.name !== "plan") return [item];
      return onPlanCommand ? [{ ...item, onCommandSelect: onPlanSelect }] : [];
    }) };
  }, [inputSuggestions, onPlanCommand, onPlanSelect]);
  const { t, i18n } = useTranslation("pages");
  const workRailLabels = useChatWorkRailLabels();
  const historyLabels = useChatHistoryLabels();
  // Native protocol replay owns the trace link, while durable history owns the
  // failure detail. The shared runtime deliberately prefers history when it is
  // available, so retain the per-run diagnostic here and render it beside the
  // corresponding historical failure after a session is reopened.
  const historyFailureTracesRef = useRef(new Map<string, Ui.ChatRunDiagnostic>());
  const [, refreshHistoryFailureTraces] = useState(0);
  const workRailLabelsRef = useRef(workRailLabels);
  workRailLabelsRef.current = workRailLabels;
  const rememberHistoryFailureTraces = useCallback((history: Ui.SessionHistory, events: Ui.ChatAguiStreamEvent[]) => {
    const diagnosticsByRun = new Map(events.flatMap((event) =>
      event.runId && event.diagnostic ? [[event.runId, event.diagnostic] as const] : []));
    let changed = false;
    for (const run of history.runs) {
      if (run.status !== "Failed" || !run.error) continue;
      const diagnostic = diagnosticsByRun.get(run.id);
      if (!diagnostic || historyFailureTracesRef.current.get(run.error) === diagnostic) continue;
      historyFailureTracesRef.current.set(run.error, diagnostic);
      changed = true;
    }
    if (changed) refreshHistoryFailureTraces((revision) => revision + 1);
  }, []);
  const renderRunNoticeExtra = useCallback((notice: Ui.AguiRunNotice) => {
    const hostContent = props.renderRunNoticeExtra?.(notice);
    if (notice.kind !== "runError" || notice.code !== "HISTORY_RUN_ERROR") return hostContent;
    const diagnostic = historyFailureTracesRef.current.get(notice.message);
    if (!diagnostic) return hostContent;
    const labels = workRailLabelsRef.current.notices;
    return <>{hostContent}<div className="ef-chat__run-notice-diagnostic">
      <code>{labels?.traceId?.(diagnostic.traceId) ?? `Trace ID: ${diagnostic.traceId}`}</code>
      {diagnostic.href ? <a href={diagnostic.href}>{labels?.viewTrace ?? "View trace"}</a> : null}
    </div></>;
  }, [props.renderRunNoticeExtra]);
  const [branchingMessageId, setBranchingMessageId] = useState<string | null>(null);
  const renderMessageActions = useCallback((message: Ui.ChatMessage) => {
    // Branching is anchored on a persisted answer: the copy keeps every reply up to it.
    const canBranch = Boolean(
      onBranchMessage
      && message.role === "ASSISTANT"
      && message.messageId
      && !message.messageId.startsWith("LOCAL-")
      && !message.messageId.startsWith("failed-run:")
      && message.content.trim(),
    );
    const branching = branchingMessageId === message.messageId;
    const label = t("chat.management.branchSession.action");
    return <>
      {canBranch ? <button
        className="ef-chat__icon-button"
        type="button"
        aria-label={label}
        title={branching ? t("chat.management.branchSession.creating") : label}
        disabled={branching}
        onClick={() => {
          setBranchingMessageId(message.messageId);
          void Promise.resolve(onBranchMessage!(message)).finally(() => setBranchingMessageId(null));
        }}
      >
        {branching
          ? <LoaderCircle aria-hidden="true" className="animate-spin" size={14} />
          : <GitBranch aria-hidden="true" size={14} />}
      </button> : null}
      <SlotOutlet
        name="chat.message.action"
        message={message}
        placement="actions"
        route={capabilityRoute}
        slotKey={message.messageId ? `message-actions:${message.messageId}` : undefined}
      />
    </>;
  }, [onBranchMessage, branchingMessageId, capabilityRoute, t]);
  const a2uiResultSessionCode = activeSession?.sessionCode ?? activeSessionCode ?? null;
  const a2uiResultExternal = !config.floating;
  const a2uiResultView = useA2uiResultBridge((state) => (
    a2uiResultExternal && a2uiResultSessionCode ? state.views[a2uiResultSessionCode] : undefined
  ));
  const setA2uiResultView = useA2uiResultBridge((state) => state.setView);
  const clearA2uiResultView = useA2uiResultBridge((state) => state.clearSession);
  const handleA2uiResultChange = useCallback<NonNullable<ChatRuntimeWindowProps["onA2uiResultChange"]>>((view) => {
    const code = view?.session.sessionId || a2uiResultSessionCode;
    if (!code) return;
    if (!view) clearA2uiResultView(code);
    else setA2uiResultView(code, view);
  }, [a2uiResultSessionCode, clearA2uiResultView, setA2uiResultView]);
  const handleA2uiResultReady = useCallback<NonNullable<ChatRuntimeWindowProps["onA2uiResultReady"]>>(() => {
    if (!a2uiResultExternal) return;
    const code = activeSession?.sessionCode ?? activeSessionCode;
    if (!code) return;
    window.dispatchEvent(new CustomEvent(OPEN_CHAT_A2UI_RESULT_EVENT, { detail: code }));
  }, [a2uiResultExternal, activeSession?.sessionCode, activeSessionCode]);
  const renderMessageAddon = useCallback<NonNullable<ChatRuntimeWindowProps["renderMessageAddon"]>>((context) => {
    const hostAddon = props.renderMessageAddon?.(context);
    const matched = hasMessageAddonEntries
      ? resolveCapabilitySlotEntries(capabilitySlotEntries, {
          name: "chat.message.action",
          placement: "addon",
          message: context.message,
        })
      : [];
    const surface = a2uiResultView?.surface;
    const targetRunId = surface?.updatedRunId ?? surface?.runId;
    const showCanvasEntry = Boolean(
      a2uiResultExternal
      && a2uiResultSessionCode
      && surface
      && !context.processMessage
      && !context.isStreaming
      && context.message.role === "ASSISTANT"
      && context.message.runId
      && (context.message.runId === targetRunId || context.message.runId === surface.runId),
    );
    if (!matched.length && !showCanvasEntry) return hostAddon ?? null;
    const canvasTitle = a2uiResultView?.title || t("chat.a2uiResult.tab");
    return <>
      {hostAddon}
      {showCanvasEntry ? (
        <button
          type="button"
          className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container)]/70 px-2.5 py-1 text-xs font-medium text-[var(--color-on-surface)] transition hover:bg-[var(--color-hover-surface)]"
          onClick={() => {
            window.dispatchEvent(new CustomEvent(OPEN_CHAT_A2UI_RESULT_EVENT, { detail: a2uiResultSessionCode }));
          }}
        >
          <LayoutPanelLeft className="size-3.5 shrink-0 text-[var(--color-on-surface-variant)]" aria-hidden="true" />
          <span className="truncate">{canvasTitle}</span>
          <span className="shrink-0 text-[var(--color-on-surface-variant)]">· {t("chat.a2uiResult.openAction")}</span>
        </button>
      ) : null}
      {matched.length ? (
        <SlotOutlet
          name="chat.message.action"
          message={context.message}
          placement="addon"
          route={capabilityRoute}
          slotKey={context.message.messageId ? `message-addon:${context.message.messageId}` : undefined}
        />
      ) : null}
    </>;
  }, [
    a2uiResultExternal,
    a2uiResultSessionCode,
    a2uiResultView?.surface,
    a2uiResultView?.title,
    capabilityRoute,
    capabilitySlotEntries,
    hasMessageAddonEntries,
    props.renderMessageAddon,
    t,
  ]);
  const renderToolResult = useCallback<NonNullable<ChatRuntimeWindowProps["renderToolResult"]>>((context, defaultView) => {
    if (props.renderToolResult) return props.renderToolResult(context, defaultView);
    const toolId = typeof context.toolId === "string" && context.toolId ? context.toolId : undefined;
    const toolResult = {
      toolName: context.toolName,
      callName: context.toolName,
      ...(toolId ? { toolId } : {}),
      args: context.args,
      result: context.result,
      ...(context.message ? { message: context.message } : {}),
      ...(context.toolCallId ? { toolCallId: context.toolCallId } : {}),
      ...(typeof context.isError === "boolean" ? { isError: context.isError } : {}),
      ...(typeof context.status === "string" ? { status: context.status } : {}),
    };
    // Only tools matched by a capability `chat.tool-card` surface (call name
    // or backend `tool.descriptor.id`) get the slot (and its raw-JSON toggle);
    // unrelated tools keep agent-ui's default body.
    const matched = resolveCapabilitySlotEntries(capabilitySlotEntries, {
      name: "chat.tool-card",
      matchTool: context.toolName,
      toolResult,
    });
    if (!matched.length) return null;
    return <SlotOutlet
      name="chat.tool-card"
      matchTool={context.toolName}
      route={capabilityRoute}
      slotKey={context.toolCallId}
      toolResult={toolResult}
      fallback={defaultView}
    />;
  }, [capabilityRoute, capabilitySlotEntries, props.renderToolResult]);
  useEffect(() => {
    historyFailureTracesRef.current.clear();
  }, [initialSession?.sessionCode]);
  const userInputLabels = useMemo(() => ({
    ariaLabel: t("chat.userInput.ariaLabel"),
    progress: (current: number, total: number) => t("chat.userInput.progress", { current, total }),
    back: t("chat.userInput.back"), next: t("chat.userInput.next"),
    continue: t("chat.userInput.continue"), confirm: t("chat.userInput.confirm"),
    approve: t("chat.userInput.approve"),
    approvalTitle: t("chat.userInput.approvalTitle"),
    approvalQuestion: (action: string) => t("chat.userInput.approvalQuestion", { action }),
    approvalFallbackQuestion: t("chat.userInput.approvalFallbackQuestion"),
    approveAll: t("chat.userInput.approveAll"),
    rejectAll: t("chat.userInput.rejectAll"),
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
    reject: t("chat.userInput.reject"), continuing: t("chat.userInput.continuing"),
    otherOptionLabel: t("chat.userInput.otherOptionLabel"),
    otherOptionDescription: t("chat.userInput.otherOptionDescription"),
    skipOptionLabel: t("chat.userInput.skipOptionLabel"),
    skipOptionDescription: t("chat.userInput.skipOptionDescription"),
    otherAnswerPlaceholder: t("chat.userInput.otherAnswerPlaceholder"),
    otherAnswerAriaLabel: (index: number) => t("chat.userInput.otherAnswerAriaLabel", { index }),
  }), [t]);
  const identityCode = agentIdentity?.agentCode;
  const identityName = agentIdentity?.name;
  const identitySessionId = initialSession?.sessionCode;
  const baseUiAdapter = useMemo(() => createAgentUiAdapter(adapter, config,
    identityCode && identityName ? { agentCode: identityCode, name: identityName, sessionId: identitySessionId } : undefined),
    [adapter, config.workspaceCode, config.taskCode, config.agentCode, identityCode, identityName, identitySessionId]);
  const queryClient = useQueryClient();
  const observeExternalEvent = useCallback((event: Ui.ChatAguiStreamEvent) => {
    const type = typeof event.type === "string" ? event.type.toUpperCase() : "";
    if (type === "RUN_FINISHED" || type === "RUN_ERROR") {
      setExternalStatus(null);
      void queryClient.invalidateQueries({ queryKey: notificationQueryKey });
      return;
    }
    if (type === "TEXT_MESSAGE_CONTENT") {
      setExternalStatus(null);
      return;
    }
    if (type !== "CUSTOM" || !("name" in event) || event.name !== "framework.external_agent") {
      return;
    }
    const value = "value" in event && event.value && typeof event.value === "object"
      ? (event.value as Record<string, unknown>)
      : null;
    if (typeof value?.Status !== "string") return;
    const parsed = parseExternalStatusPayload(value.Status);
    if (!parsed) return;
    setExternalStatus("clear" in parsed ? null : parsed);
  }, [queryClient]);
  const terminalTrackerRef = useRef(createLiveTerminalEventTracker());
  const activityTrackerRef = useRef(createLiveActivityTracker());
  const resolvedWorkspaceCode = activeSession?.workspaceCode ?? config.workspaceCode ?? initialSession?.workspaceCode ?? null;
  const resolvedAssistantCode = activeSession?.ownerAssistantCode ?? initialSession?.ownerAssistantCode
    ?? (initialSession?.sourceCode?.startsWith("__assistant:") ? initialSession.sourceCode.slice("__assistant:".length) : null);
  const sessionChangeControllerRef = useRef<ReturnType<typeof createSessionChangeSubscriptionController> | null>(null);
  if (!sessionChangeControllerRef.current) {
    sessionChangeControllerRef.current = createSessionChangeSubscriptionController({
      visible: chatVisible,
      workspaceCode: resolvedWorkspaceCode,
      assistantCode: resolvedAssistantCode,
    });
  }
  useEffect(() => {
    sessionChangeControllerRef.current?.setContext({
      visible: chatVisible,
      workspaceCode: resolvedWorkspaceCode,
      assistantCode: resolvedAssistantCode,
    });
  }, [chatVisible, resolvedWorkspaceCode, resolvedAssistantCode]);
  const uiAdapter = useMemo<Ui.ChatAdapter>(() => {
    const wrapHandlers = (sessionId: string, events?: Ui.ChatStreamHandlers): Ui.ChatStreamHandlers | undefined => {
      if (!events) return undefined;
      return {
        ...events,
        onAguiEvent: (event) => {
          observeExternalEvent(event);
          const rawEvent = event as unknown as Record<string, unknown>;
          const targetSession = (typeof rawEvent.threadId === "string" && rawEvent.threadId) || sessionId;
          if (targetSession) {
            observeAgentTerminalEvent(targetSession, rawEvent, terminalTrackerRef.current, { revealPanel: false });
            observeSessionActivityEvent(targetSession, rawEvent, activityTrackerRef.current);
            const eventType = typeof rawEvent.type === "string" ? rawEvent.type.toUpperCase() : "";
            if (eventType === "RUN_FINISHED" || eventType === "RUN_ERROR") {
              const runId = typeof rawEvent.runId === "string" && rawEvent.runId ? rawEvent.runId : null;
              mcpInteractions.clearElicitationsForRun(targetSession, runId);
            } else {
              mcpInteractions.capture(targetSession, event);
            }
          }
          events.onAguiEvent?.(event);
        },
      };
    };
    return {
      ...baseUiAdapter,
      loadHistory: baseUiAdapter.loadHistory ? async (...args) => {
        const history = await baseUiAdapter.loadHistory!(...args);
        extractActivatedSkillsFromHistory(args[0], history);
        // Fetch this once per initial history page. Failures here must not
        // prevent the durable conversation history itself from rendering.
        if (!args[1].cursor && baseUiAdapter.loadProtocolEvents) {
          const events = await baseUiAdapter.loadProtocolEvents(args[0]).catch(() => []);
          rememberHistoryFailureTraces(history, events);
        }
        return history;
      } : undefined,
      streamMessage: (s, i, events, signal) => {
        if (i.requestedSkills?.length) {
          useSessionActivityStore.getState().recordSkills(
            s.sessionId,
            i.requestedSkills.map((name) => ({ name, source: "requested" })),
          );
        }
        const watch = watchedSubmission.current;
        return baseUiAdapter.streamMessage(s, i, wrapHandlers(s.sessionId, events), signal).catch((error) => {
          if (watch && watch.content === i.content && !signal?.aborted) watch.fail();
          throw error;
        });
      },
      answerUserInputRequestStream: baseUiAdapter.answerUserInputRequestStream
        ? (s, id, i, events, signal) => baseUiAdapter.answerUserInputRequestStream!(s, id, i, wrapHandlers(s.sessionId, events), signal)
        : undefined,
      sendA2uiActionStream: baseUiAdapter.sendA2uiActionStream
        ? (s, i, events, signal) => baseUiAdapter.sendA2uiActionStream!(s, i, wrapHandlers(s.sessionId, events), signal)
        : undefined,
      subscribeSessionChanges: (sessionId, onChange) => (
        sessionChangeControllerRef.current?.subscribe(sessionId, onChange) ?? (() => {})
      ),
    };
  }, [baseUiAdapter, observeExternalEvent, rememberHistoryFailureTraces, mcpInteractions.capture, mcpInteractions.clearElicitationsForRun]);
  const session = useMemo(() => initialSession ? toUiSession(initialSession,
    initialSession.agentCode === identityCode ? identityName : undefined) : initialSession, [initialSession, identityCode, identityName]);
  const attachments = useMemo(() => pendingAttachments?.map(toUiAttachment), [pendingAttachments]);
  const downloadAttachment = useMemo(() => attachmentDownloader
    ? (value: Ui.ChatMessageAttachment) => attachmentDownloader(fromUiAttachment(value))
    : undefined, [attachmentDownloader]);
  const handleSession = useCallback((value: Ui.ChatSession | null) => {
    setActiveSessionCode(value?.sessionId ?? null);
    const mapped = value ? fromUiSession(value) : null;
    const origin = initialSessionRef.current;
    // Generic completion responses omit host ownership. Retain it only for
    // the same session, including approval resumes and metric inspection.
    const nextSession = mapped && origin?.sessionCode === mapped.sessionCode
      ? { ...mapped, ownerAssistantCode: mapped.ownerAssistantCode ?? origin.ownerAssistantCode, purpose: mapped.purpose ?? origin.purpose }
      : mapped;
    setActiveSession(nextSession);
    onSessionChange?.(nextSession);
  }, [onSessionChange]);
  const openContext = useCallback(() => {
    if (config.floating && activeSession?.ownerAssistantCode) {
      setContextOpen(true);
      return;
    }
    window.dispatchEvent(new CustomEvent(OPEN_CHAT_CONTEXT_EVENT, { detail: activeSession }));
  }, [activeSession, config.floating]);
  const handleAttachments = useCallback((value: Ui.ChatMessageAttachment[]) =>
    onPendingAttachmentsChange?.(value.map(fromUiAttachment)), [onPendingAttachmentsChange]);
  const handleArtifactPreview = useCallback((message: Ui.ChatMessage, item: Ui.ChatArtifactItem) => {
    if (onArtifactPreview) {
      onArtifactPreview(message, item);
      return;
    }
    const sessionCode = message.sessionId;
    const workspaceCode = chatWorkspaceForSession(sessionCode) ?? (activeSession?.sessionCode === sessionCode
      ? activeSession.workspaceCode ?? config.workspaceCode ?? ""
      : initialSessionRef.current?.sessionCode === sessionCode
        ? initialSessionRef.current.workspaceCode ?? config.workspaceCode ?? ""
        : config.workspaceCode ?? "");
    setArtifactPreview({ sessionCode, workspaceCode, runCode: message.runId ?? activeSession?.lastRunCode ?? "", item });
  }, [activeSession, config.workspaceCode, onArtifactPreview]);
  const handleArtifactAction = useCallback((message: Ui.ChatMessage, item: Ui.ChatArtifactItem, action: Ui.ChatArtifactAction) => {
    if (action === "save") toast.success(t("chat.artifactPreview.saveSuccess", { name: item.display }));
    props.onArtifactAction?.(message, item, action);
  }, [props.onArtifactAction, t, toast]);
  // Host callbacks may be inline. Their identity must not trigger another
  // runtime-state notification and a host refresh/render feedback loop.
  const runStateCallback = useRef(onRunStateChange);
  runStateCallback.current = onRunStateChange;
  const handleRun = useCallback((value: Ui.ChatRuntimeRunState) => {
    if (value.sessionId && !value.loading) {
      window.dispatchEvent(new CustomEvent("tron:chat-session-run-state", {
        detail: { sessionCode: value.sessionId, active: value.active },
      }));
    }
    setMetricsRunSessionCode(value.active ? value.sessionId ?? null : null);
    if (!value.active) setExternalStatus(null);
    if (wasRunActiveRef.current && !value.active && value.sessionId) {
      // A poll started before completion may not include the final usage.
      const queryKey = composerMetricsKey(value.sessionId);
      void queryClient.cancelQueries({ queryKey });
      void queryClient.invalidateQueries({ queryKey });
      // Reconcile pending MCP elicitations once a run stops/finishes so no
      // ghost card remains if the resolved SSE frame was missed.
      mcpInteractions.reconcile(value.sessionId);
    }
    wasRunActiveRef.current = value.active;
    runStateCallback.current?.({
      loading: value.loading, active: value.active, runCode: value.runId, sessionCode: value.sessionId, supportsSteer: value.supportsSteer, operationKind: value.operationKind,
    });
  }, [queryClient, mcpInteractions.reconcile]);
  const createInput = useCallback((value: Ui.ChatSession, content: string, files: Ui.ChatMessageAttachment[]) => {
    const hostSession = fromUiSession(value);
    if (onPlanCommand) {
      const plan = extractPlanCommand(content);
      if (plan.requested) {
        // `/plan` is a host command, not chat content: strip it and keep the
        // message out of the transcript. The runtime clears the draft on success
        // only, so the command clears it here. A description is sent after the
        // mode is stored, so the run is admitted in plan mode.
        changeDraft("");
        if (!plan.content) {
          void onPlanCommand(hostSession, "toggle").catch(() => undefined);
          return null;
        }
        const restoreDraft = () => {
          if (!draftRef.current) changeDraft(content);
        };
        void onPlanCommand(hostSession, "ensure", { content: plan.content, attachments: files.map(fromUiAttachment) })
          .then((sent) => {
            if (!sent) {
              restoreDraft();
              return;
            }
            if (files.length) onPendingAttachmentsChange?.([]);
          })
          .catch(restoreDraft);
        return null;
      }
    }
    const hostFiles = files.map(fromUiAttachment);
    const input: SendChatMessageInput | null = createSendInput ? createSendInput(hostSession, content, hostFiles) : {
      content, attachments: hostFiles, workspaceCode: hostSession.workspaceCode,
      taskCode: hostSession.taskCode ?? config.taskCode,
      agentCode: config.agentCode, clientCapabilities: { userInputRequests: true },
    };
    if (!input) return null;
    // Capability page context rides with the message snapshot; it never
    // triggers a send itself. The route-scoped active page supplies canonical
    // metadata, this window's transient attach-context sits on top, and a
    // host-captured snapshot (MainAgentChatWindow) keeps its canonical route
    // fields. Hidden keep-alive page context never creates a PACK_PAGE origin.
    const pageContext = composeComposerCapabilityContext({
      pathname: location.pathname,
      base: input.pageContext,
      attached: attachedCapabilityContextRef.current,
    }) ?? input.pageContext ?? null;
    if (attachedCapabilityContextRef.current) attachedCapabilityContextRef.current = null;
    return toUiInput(pageContext ? { ...input, pageContext } : input);
  }, [changeDraft, createSendInput, config.taskCode, config.agentCode, location.pathname, onPlanCommand, onPendingAttachmentsChange]);
  const externalStatusNotice = useMemo(() => {
    if (!externalStatus) return null;
    const headline = externalStatus.status === "retry_scheduled"
      ? (externalStatus.attempt
        ? t("chat.workRail.externalStatus.retryScheduledWithAttempt", { attempt: externalStatus.attempt })
        : t("chat.workRail.externalStatus.retryScheduled"))
      : t("chat.workRail.externalStatus.stepFailed");
    const delayLabel = externalStatus.status === "retry_scheduled" && externalStatus.retryAfterMs && externalStatus.retryAfterMs > 0
      ? t("chat.workRail.externalStatus.retryInSeconds", { seconds: Math.max(1, Math.ceil(externalStatus.retryAfterMs / 1000)) })
      : null;
    const detailText = [delayLabel, externalStatus.message].filter(Boolean).join(" · ");
    return (
      <div
        role="status"
        className="mx-1 mb-1.5 flex items-center gap-2 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-2.5 py-1.5 text-xs text-[var(--color-on-surface-variant)]"
      >
        <span className="font-medium text-[var(--color-on-surface)]">{headline}</span>
        {detailText ? <span className="truncate">{detailText}</span> : null}
      </div>
    );
  }, [externalStatus, t]);
  const metrics = !agentIdentity && (
    <ChatComposerMetrics
      adapter={adapter}
      assistantCode={activeSession?.ownerAssistantCode}
      workspaceCode={activeSession?.workspaceCode ?? config.workspaceCode}
      sessionCode={activeSessionCode}
      visible={chatVisible}
      running={metricsRunSessionCode === activeSessionCode}
      onOpen={openContext}
    />
  );
  const mcpInteractionTop = chatVisible
    && (mcpInteractions.elicitations.length > 0 || mcpInteractions.stepUps.length > 0)
    ? (
      <div className="mx-1 mb-2 max-h-[min(60dvh,34rem)] space-y-2 overflow-y-auto">
        {mcpInteractions.elicitations.map((request) => (
          <McpElicitationCard
            key={`mcp-elicitation:${request.id}`}
            request={request}
            onResolved={() => mcpInteractions.removeElicitation(request.sessionCode, request.id)}
          />
        ))}
        {mcpInteractions.stepUps.map((request) => (
          <McpStepUpAuthCard
            key={`mcp-step-up:${request.id}`}
            request={request}
            onResolved={() => mcpInteractions.removeStepUp(request.sessionCode, request.id)}
            onDismiss={() => mcpInteractions.removeStepUp(request.sessionCode, request.id)}
          />
        ))}
      </div>
    )
    : null;
  const a2uiCanvasShortcut = a2uiResultExternal
    && a2uiResultSessionCode
    && a2uiResultView?.surface ? (
      <div className="mx-1 mb-1.5 flex items-center">
        <button
          type="button"
          className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-2.5 py-1 text-xs text-[var(--color-on-surface)] transition hover:bg-[var(--color-hover-surface)]"
          onClick={() => {
            window.dispatchEvent(new CustomEvent(OPEN_CHAT_A2UI_RESULT_EVENT, { detail: a2uiResultSessionCode }));
          }}
        >
          <LayoutPanelLeft className="size-3.5 shrink-0 text-[var(--color-on-surface-variant)]" aria-hidden="true" />
          <span className="truncate font-medium">{a2uiResultView.title || t("chat.a2uiResult.tab")}</span>
          <span className="shrink-0 text-[var(--color-on-surface-variant)]">· {t("chat.a2uiResult.openAction")}</span>
        </button>
      </div>
    ) : null;
  const chatContent = <>
    <ChatRuntimeWindow {...props}
    a2uiResultPlacement={a2uiResultExternal ? "external" : "inline"}
    onA2uiResultChange={a2uiResultExternal ? handleA2uiResultChange : undefined}
    onA2uiResultReady={a2uiResultExternal ? handleA2uiResultReady : undefined}
    renderMessageActions={onBranchMessage || hasMessageActionEntries ? renderMessageActions : undefined}
    renderMessageAddon={a2uiResultExternal || props.renderMessageAddon || hasMessageAddonEntries ? renderMessageAddon : undefined}
    renderToolResult={renderToolResult} adapter={uiAdapter} attachmentDownloader={downloadAttachment} submitterRef={runtimeSubmitterRef}
    composerTop={(props.composerTop || composerSelectors || metrics || externalStatusNotice || mcpInteractionTop || a2uiCanvasShortcut) ? <>
      {mcpInteractionTop}
      {a2uiCanvasShortcut}
      {props.composerTop}
      {(composerSelectors || metrics) && (
        <div className="mx-1 flex min-w-0 items-center gap-1 pb-2">
          {composerSelectors}
          {metrics && <div className="flex min-w-0 flex-1">{metrics}</div>}
        </div>
      )}
      {externalStatusNotice}
    </> : undefined}
    onArtifactPreview={handleArtifactPreview}
    draft={draft} onDraftChange={changeDraft} composerRef={setComposerRef}
    renderAttachmentControl={props.renderAttachmentControl ?? ((control) => <ChatAttachmentButton {...control} />)}
    footerAddon={<>
      <ComposerControls disabled={sessionArchived}>{footerAddon}</ComposerControls>
      <ComposerCapabilityActions route={capabilityRoute} archived={sessionArchived} />
      <ChatSpeechButton
        composer={composerRef}
        active={chatVisible && !config.disabledInput}
        scope={`${config.workspaceCode ?? ""}:${speechScope ?? initialSession?.sessionCode ?? activeSessionCode ?? "draft"}`}
        floating={Boolean(config.floating)}
        onTranscript={appendTranscript}
      />
    </>}
    confirmDeleteTurn={props.confirmDeleteTurn ?? turnDeletion.confirm}
    errorDisplay="external" onError={onError ?? feedback.error} onInfo={onInfo ?? feedback.info}
    config={{ ...config, ...composerSuggestions, defaultSessionId: config.defaultSessionCode,
      turnDeletionLabels: { action: t("chat.management.deleteTurn.action"), confirm: t("chat.management.deleteTurn.description"), failed: t("chat.management.toasts.chatDeleteFailedTitle") },
      resizeHint: t("chat.floating.resizeHint"),
      locale: config.locale ?? i18n.language,
      showReasoningCards: workPreferences.showReasoningCards,
      runningEnterSubmitMode: workPreferences.runningEnterSubmitMode,
      inputPlaceholder: "",
      queuedInputPlaceholder: "",
      steeringInputPlaceholder: "",
      annotationLabels: i18n.language.startsWith("zh") ? zhChatAnnotationLabels : defaultChatAnnotationLabels,
      workRailLabels: config.workRailLabels ?? workRailLabels,
      historyLabels: config.historyLabels ?? historyLabels,
      userInputLabels: config.userInputLabels ?? userInputLabels,
    }}
    initialSession={session} pendingAttachments={attachments} createSendInput={createInput}
    onSessionChange={handleSession} onPendingAttachmentsChange={handleAttachments} onRunStateChange={handleRun}
    onArtifactAction={handleArtifactAction} renderRunNoticeExtra={renderRunNoticeExtra} />
    {artifactPreview ? <ChatArtifactPreviewDialog
      open
      onOpenChange={(open) => { if (!open) setArtifactPreview(null); }}
      sessionCode={artifactPreview.sessionCode}
      workspaceCode={artifactPreview.workspaceCode}
      runCode={artifactPreview.runCode}
      item={artifactPreview.item}
    /> : null}
    <Dialog open={contextOpen} onOpenChange={setContextOpen}>
      <DialogContent className="flex h-[min(80dvh,900px)] flex-col sm:max-w-3xl">
        <DialogHeader><DialogTitle>{t("chat.shortTermMemory.shortTermMemoryTab")}</DialogTitle></DialogHeader>
        <div className="relative min-h-0 flex-1">
          {contextOpen && activeSession?.ownerAssistantCode && <Suspense fallback={null}><ChatContextInspector session={activeSession} /></Suspense>}
        </div>
      </DialogContent>
    </Dialog>
  </>;
  const wrapWithContainer = config.floating === false || Boolean(className);
  return <>{turnDeletion.dialog}
    {activeSession && chatVisible && <SudoPasswordDialog
      key={activeSession.sessionCode} sessionCode={activeSession.sessionCode}
      workspaceCode={activeSession.workspaceCode ?? config.workspaceCode ?? ""}
      assistantCode={activeSession.ownerAssistantCode ?? undefined} />}
    {wrapWithContainer ? (
      <div className={cn(config.floating === false && "ef-chat", className)}>
        {chatContent}
      </div>
    ) : chatContent}
  </>;
}
