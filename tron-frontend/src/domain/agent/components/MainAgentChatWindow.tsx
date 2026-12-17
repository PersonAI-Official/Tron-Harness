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
import { AgentChatWindow } from "@/domain/chat/components/AgentChatWindow";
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

interface MainAgentChatWindowProps {
  currentUserDisplayName?: string;
  floatingSubtitle?: string;
  floatingTitle?: string;
  footerAddon?: ReactNode;
  getPageContext?: () => SendChatMessageInput["pageContext"];
  workspaceCode?: string;
  windowState?: ChatFloatingState;
  onWindowStateChange?: (state: ChatFloatingState) => void;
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
