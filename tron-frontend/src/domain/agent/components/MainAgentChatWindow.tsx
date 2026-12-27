import { useNavigate } from "react-router";
import { useQueryClient } from "@tanstack/react-query";
import { useProfileStore } from "@/store/profileStore";
import { getAwakening, type AwakeningStatus } from "@/domain/assistant/api/assistantApi";
import {
  defaultMainAgentWindowState,
  MAIN_AGENT_WINDOW_STORAGE_KEY,
} from "@/domain/agent/model/mainAgentWindowState";
import {
  readFloatingState,
  writeFloatingState,
  type ChatFloatingState,
  type ChatSession,
  type SendChatMessageInput,
} from "@tron/chat-core";
import { createInternalChatAdapter } from "@tron/chat-internal-adapter";
import { AgentChatWindow, type AgentChatSubmitter } from "@/domain/chat/components/AgentChatWindow";
import { getCapabilityCatalogSnapshot } from "@/domain/capability-ui";
import { ModelSetupGuideNotice } from "@/domain/model/components/ModelSetupGuide";
import { useModelReadiness } from "@/domain/model/hooks/useModelReadiness";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";

import { MarkdownLink } from "@/components/markdown-link";
import { useChatWorkRailLabels, useChatHistoryLabels } from "@/domain/chat";
import { DesktopBridge } from "@/shared/desktop/DesktopBridge";
import { OPEN_CHATS_PAGE_VIEW_EVENT } from "@/shared/lib/shellEvents";
import { useToast } from "@/components/ui/toast";
import { useTheme } from "@/shared";
import { applyCurrentLocaleHeader } from "@/i18n";
import { useChatFeedback } from "@/domain/chat/hooks/useChatFeedback";
import { resolveMainAssistantSession } from "@/domain/assistant/api/assistantApi";
import { useAssistants } from "@/domain/assistant/hooks/useAssistants";
import { Button } from "@/components/ui/button";

export interface CapabilityAssistantOpenRequest {
  id: number;
  prefill?: string;
  autoSend?: boolean;
  packId?: string;
  /**
   * `navigator.userActivation.isActive` captured synchronously when the
   * `tron:open-main-assistant` event was dispatched. Never accepted from the
   * event detail, which a plugin could forge.
   */
  userActivated?: boolean;
}

interface MainAgentChatWindowProps {
  currentUserDisplayName?: string;
  floatingSubtitle?: string;
  floatingTitle?: string;
  footerAddon?: ReactNode;
  getPageContext?: () => SendChatMessageInput["pageContext"];
  workspaceCode?: string;
  windowState?: ChatFloatingState;
  onWindowStateChange?: (state: ChatFloatingState) => void;
  /** Request forwarded by the shell after opening this window from a capability surface. */
  openAssistantRequest?: CapabilityAssistantOpenRequest | null;
  onAssistantRequestHandled?: () => void;
}

/**
 * `ctx.chat.openAssistant({ autoSend })` is best effort: an auto-send requires
 * both a granted `host.chat.run` permission for the pack and a live user
 * activation captured when the request was dispatched. A request that does
 * not name a pack can never auto-send.
 */
function capturedUserActivation(): boolean {
  if (typeof navigator === "undefined") return false;
  const activation = (navigator as Navigator & { userActivation?: { isActive?: boolean } }).userActivation;
  return activation?.isActive === true;
}

function canAutoSendCapabilityRequest(
  request: Pick<CapabilityAssistantOpenRequest, "packId" | "userActivated">,
) {
  if (request.userActivated !== true) return false;
  if (!request.packId) return false;
  const pack = getCapabilityCatalogSnapshot().find((item) => item.packId === request.packId);
  return Boolean(pack?.grants.includes("host.chat.run"));
}

// Session creation is deduplicated by the server and scoped to the current account.
function resolvePlatformSession() {
  return resolveMainAssistantSession();
}

export function MainAgentChatWindow({
  currentUserDisplayName,
  floatingSubtitle,
  floatingTitle,
  footerAddon,
  getPageContext,
  workspaceCode,
  windowState,
  onWindowStateChange,
  openAssistantRequest,
  onAssistantRequestHandled,
}: MainAgentChatWindowProps) {
  const toast = useToast();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const userCode = useProfileStore((state) => state.session?.user.userCode);
  const [awakening, setAwakening] = useState<AwakeningStatus | null>(null);
  useEffect(() => {
    let active = true;
    void getAwakening()
      .then((s) => {
        if (active) setAwakening(s);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [userCode]);
  const feedback = useChatFeedback();
  const { t } = useTranslation("pages");
  const readiness = useModelReadiness().data ?? null;
  const modelBlocked = Boolean(readiness && (!readiness.chatReady || !readiness.autoChatReady));
  const assistants = useAssistants();
  const mainAssistantName = assistants.data?.find((assistant) => assistant.isMain)?.name;
  const chatTitle = floatingTitle ?? mainAssistantName ?? t("assistant.mainConversation");
  const { agentReplyEffect, agentReplySpeed } = useTheme();
  const workRailLabels = useChatWorkRailLabels();
  const historyLabels = useChatHistoryLabels();
  const desktopBridge = useMemo(() => new DesktopBridge(), []);
  const openMarkdownLinkInChatsSidebar = useCallback((url: string) => {
    window.dispatchEvent(
      new CustomEvent(OPEN_CHATS_PAGE_VIEW_EVENT, { detail: url })
    );
  }, []);
  const openMarkdownLink = useCallback(
    (url: string) => {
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
    },
    [desktopBridge, t, toast]
  );
  const platformSessionRef = useRef<ChatSession | null>(null);
  const adapter = useMemo(
    () =>
      createInternalChatAdapter({
        workspaceCode: null,
        getHeaders: () => {
          const headers = applyCurrentLocaleHeader(new Headers());
          const owner = platformSessionRef.current?.ownerAssistantCode;
          if (owner) headers.set("X-Assistant-Code", owner);
          return headers;
        },
      }),
    []
  );
  const controlledWindowState = Boolean(windowState && onWindowStateChange);
  const [localWindowState, setLocalWindowState] = useState<ChatFloatingState>(
    () =>
      readFloatingState(
        MAIN_AGENT_WINDOW_STORAGE_KEY,
        defaultMainAgentWindowState
      )
  );
  const resolvedWindowState = controlledWindowState
    ? (windowState as ChatFloatingState)
    : localWindowState;
  const [persistedSession, setPersistedSession] = useState<ChatSession | null>(
    null
  );
  platformSessionRef.current = persistedSession;
  const [assistantDraft, setAssistantDraft] = useState("");
  const submitterRef = useRef<AgentChatSubmitter | null>(null);
  const [pendingAssistantRequest, setPendingAssistantRequest] = useState<CapabilityAssistantOpenRequest | null>(null);
  const handledAssistantRequestIdRef = useRef<number | null>(null);
  const [resolutionError, setResolutionError] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    if (!controlledWindowState) {
      writeFloatingState(MAIN_AGENT_WINDOW_STORAGE_KEY, localWindowState);
    }
  }, [controlledWindowState, localWindowState]);

  const handleWindowStateChange = useCallback(
    (nextState: ChatFloatingState) => {
      if (controlledWindowState) {
        onWindowStateChange?.(nextState);
        return;
      }
      setLocalWindowState(nextState);
    },
    [controlledWindowState, onWindowStateChange]
  );

  const enqueueAssistantOpenRequest = useCallback((request: CapabilityAssistantOpenRequest) => {
    if (handledAssistantRequestIdRef.current === request.id) return;
    handledAssistantRequestIdRef.current = request.id;
    setPendingAssistantRequest(request);
    if (!resolvedWindowState.open || resolvedWindowState.collapsed) {
      handleWindowStateChange({ ...resolvedWindowState, open: true, collapsed: false });
    }
  }, [handleWindowStateChange, resolvedWindowState]);

  // Capability surfaces (and the shell fallback when this window was closed)
  // dispatch `tron:open-main-assistant`; keep listening while mounted so the
  // window can be reused without remounting.
  useEffect(() => {
    const handleOpenMainAssistant = (event: Event) => {
      const detail = (event as CustomEvent<{ prefill?: string; autoSend?: boolean; packId?: string }>).detail;
      if (!detail || typeof detail !== "object") return;
      enqueueAssistantOpenRequest({
        id: Date.now() + Math.random(),
        prefill: typeof detail.prefill === "string" ? detail.prefill : undefined,
        autoSend: detail.autoSend === true,
        packId: typeof detail.packId === "string" ? detail.packId : undefined,
        // Capture at dispatch time: checking this after the lazy window and
        // session resolution is both stale and vulnerable to unrelated clicks.
        userActivated: capturedUserActivation(),
      });
    };
    window.addEventListener("tron:open-main-assistant", handleOpenMainAssistant);
    return () => window.removeEventListener("tron:open-main-assistant", handleOpenMainAssistant);
  }, [enqueueAssistantOpenRequest]);

  useEffect(() => {
    if (openAssistantRequest) enqueueAssistantOpenRequest(openAssistantRequest);
  }, [openAssistantRequest, enqueueAssistantOpenRequest]);

  // Apply the request only once the platform session exists so the composer is
  // mounted (prefill) and host-generated auto-send can go through admission.
  useEffect(() => {
    const request = pendingAssistantRequest;
    if (!request || !persistedSession) return;
    const prefill = request.prefill?.trim() ?? "";
    const autoSend = request.autoSend === true
      && Boolean(prefill)
      && !modelBlocked
      && canAutoSendCapabilityRequest(request);
    let sent = false;
    if (autoSend && submitterRef.current) {
      sent = true;
      setAssistantDraft("");
      void submitterRef.current.submit({ content: prefill, attachments: [] })
        .then((accepted) => {
          if (!accepted) setAssistantDraft((current) => current || prefill);
        })
        .catch((reason: unknown) => {
          console.warn("Capability auto-send failed; keeping the draft editable", reason);
          setAssistantDraft((current) => current || prefill);
        });
    }
    if (!sent && prefill) {
      setAssistantDraft((current) => {
        if (!current.trim()) return prefill;
        return `${current}${/\s$/.test(current) ? "" : "\n"}${prefill}`;
      });
    }
    setPendingAssistantRequest(null);
    onAssistantRequestHandled?.();
  }, [pendingAssistantRequest, persistedSession, modelBlocked, onAssistantRequestHandled]);

  const handleSessionChange = useCallback((nextSession: ChatSession | null) => {
    // Chat completion returns a generic Session; PersonAI ownership is resolved by
    // the platform endpoint and must survive updates to that same conversation.
    setPersistedSession((current) =>
      current && nextSession?.sessionCode === current.sessionCode
        ? {
            ...nextSession,
            ownerAssistantCode: current.ownerAssistantCode,
            purpose: current.purpose,
          }
        : nextSession
    );
  }, []);

  const windowConfig = useMemo(
    () => ({
      agentCode: persistedSession?.agentCode ?? undefined,
      disabledInput: modelBlocked,
      floating: true,
      showNewSession: false,
      inputPlaceholder: t("assistant.messagePlaceholder"),
      storageKey: MAIN_AGENT_WINDOW_STORAGE_KEY,
      title: chatTitle,
      workRailLabels,
      historyLabels,
      workspaceCode: undefined,
    }),
    [modelBlocked, workRailLabels, historyLabels, persistedSession?.agentCode, chatTitle, t]
  );
  const createSendInput = useCallback(
    (
      session: ChatSession,
      content: string,
      attachments: NonNullable<SendChatMessageInput["attachments"]>
    ): SendChatMessageInput | null => {
      if (modelBlocked) return null;
      const pageContext = getPageContext?.() ?? null;
      return {
        agentCode: session.agentCode,
        attachments: attachments.length ? attachments : undefined,
        clientCapabilities: { userInputRequests: true },
        content,
        modelSelection: { kind: "Auto" },
        pageContext,
        taskCode: session.taskCode,
        workspaceCode: pageContext?.workspaceCode ?? workspaceCode ?? null,
      };
    },
    [getPageContext, modelBlocked, workspaceCode]
  );

  const handleError = useCallback(
    (message: string, title?: string) => {
      feedback.error(message, title);
    },
    [feedback.error]
  );

  const handleInfo = useCallback(
    (message: string, title?: string) => {
      feedback.info(message, title);
    },
    [feedback.info]
  );

  useEffect(() => {
    if (!resolvedWindowState.open) return;
    let active = true;
    setPersistedSession(null);
    setResolutionError(null);
    void resolvePlatformSession()
      .then((session) => {
        if (active) setPersistedSession(session);
      })
      .catch((reason: unknown) => {
        if (active)
          setResolutionError(
            reason instanceof Error ? reason.message : String(reason)
          );
      });
    return () => {
      active = false;
    };
  }, [resolvedWindowState.open, retry, userCode]);

  if (!persistedSession)
    return resolvedWindowState.open && resolutionError ? (
      <div
        role="dialog"
        aria-label={chatTitle}
        className="fixed bottom-4 right-4 z-50 max-w-sm rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] p-4 shadow-lg"
      >
        <p role="alert">{resolutionError}</p>
        <Button
          className="mt-3"
          onClick={() => setRetry((value) => value + 1)}
        >
          {t("assistant.retry")}
        </Button>
        <Button
          className="ml-2"
          variant="ghost"
          onClick={() =>
            handleWindowStateChange({ ...resolvedWindowState, open: false })
          }
        >
          {t("assistant.close")}
        </Button>
      </div>
    ) : null;

  return (
    <>
      <AgentChatWindow
        agentReplyEffect={agentReplyEffect}
        agentReplySpeed={agentReplySpeed}
        adapter={adapter}
        config={windowConfig}
        showHistoryRail={false}
        createSendInput={createSendInput}
        currentUserDisplayName={currentUserDisplayName}
        floatingSubtitle={floatingSubtitle ?? t("assistant.platform")}
        floatingTitle={chatTitle}
        footerAddon={
          <>
            {awakening && awakening.state !== "Ready" && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => navigate("/awakening")}
              >
                {t("awakening.continue")}
              </Button>
            )}
            {footerAddon}
          </>
        }
        onRunStateChange={(state) => {
          if (!state.active) {
            void queryClient.invalidateQueries({ queryKey: ["assistants"] });
            void getAwakening()
              .then(setAwakening)
              .catch(() => {});
          }
        }}
        initialSession={persistedSession}
        composerTop={modelBlocked && readiness ? (
          <ModelSetupGuideNotice
            readiness={readiness}
            variant="composer"
            mode="auto-route"
            onBeforeNavigate={() => handleWindowStateChange({ ...resolvedWindowState, open: false })}
          />
        ) : undefined}
        onError={handleError}
        onInfo={handleInfo}
        onSessionChange={handleSessionChange}
        draft={assistantDraft}
        onDraftChange={setAssistantDraft}
        submitterRef={submitterRef}
        windowState={resolvedWindowState}
        onWindowStateChange={handleWindowStateChange}
        renderMarkdownLink={({ href, children }) => (
          <MarkdownLink
            href={href}
            onOpenInternal={openMarkdownLinkInChatsSidebar}
            onOpenExternal={openMarkdownLink}
          >
            {children}
          </MarkdownLink>
        )}
      />
    </>
  );
}
