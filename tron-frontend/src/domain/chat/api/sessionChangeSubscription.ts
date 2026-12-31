import type { ChatSessionChangeEvent, ChatSessionChangeKind } from "@personai/agent-ui-chat-core";
import { assistantSessionsEventsEndpoint } from "@/domain/assistant/api/assistantApi";
import { chatApiEndpoints } from "@/domain/chat/api/chatApi";
import { buildApiUrl } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { subscribeSharedEvent } from "@/shared/api/sharedEventStream";

export const CHAT_SESSION_RESYNC_EVENT = "tron:chat-session-resync";
const INITIAL_HANDSHAKE_SUPPRESS_MS = 500;
const FOCUS_THROTTLE_MS = 1000;

export interface ParsedSessionChangeSsePayload {
  reason?: "connected" | "lagged";
  workspaceCode?: string;
  sessionCode?: string;
  kind?: ChatSessionChangeKind;
  runCode?: string | null;
}

const VALID_CHANGE_KINDS = new Set<ChatSessionChangeKind>([
  "metadata_changed",
  "run_started",
  "run_finished",
  "history_changed",
  "resync",
]);

export function parseSessionChangeSsePayload(raw: string): ParsedSessionChangeSsePayload {
  if (!raw) return {};
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== "object") return {};
    const reason = parsed.reason === "connected" || parsed.reason === "lagged"
      ? parsed.reason
      : undefined;
    const workspaceCode = typeof parsed.workspaceCode === "string" && parsed.workspaceCode.trim()
      ? parsed.workspaceCode.trim()
      : undefined;
    const sessionCode = typeof parsed.sessionCode === "string" && parsed.sessionCode.trim()
      ? parsed.sessionCode.trim()
      : undefined;
    const kind = typeof parsed.kind === "string" && VALID_CHANGE_KINDS.has(parsed.kind as ChatSessionChangeKind)
      ? (parsed.kind as ChatSessionChangeKind)
      : undefined;
    const runCode = typeof parsed.runCode === "string" && parsed.runCode.trim()
      ? parsed.runCode.trim()
      : null;
    return { reason, workspaceCode, sessionCode, kind, runCode };
  } catch {
    return {};
  }
}

export function dispatchChatSessionResync(sessionCode: string) {
  if (typeof window === "undefined" || !sessionCode) return;
  window.dispatchEvent(new CustomEvent<{ sessionCode: string }>(CHAT_SESSION_RESYNC_EVENT, {
    detail: { sessionCode },
  }));
}

export interface SessionChangeSubscriptionController {
  /** Update visibility/scope dynamically without tearing down the adapter callback. */
  setContext: (context: {
    visible: boolean;
    workspaceCode?: string | null;
    assistantCode?: string | null;
  }) => void;
  /** Subscribe one open chat window session to out-of-band change signals. */
  subscribe: (
    sessionId: string,
    onChange: (event?: ChatSessionChangeEvent) => void,
  ) => () => void;
}

/**
 * Coordinates workspace SSE (reusing the SharedWorker-multiplexed
 * `session-groups/events` stream — zero extra HTTP/1.1 connections),
 * assistant SSE (subscribed only while visible), tab visibility catch-up,
 * throttled window focus catch-up, and local `tron:chat-session-resync` events.
 */
export function createSessionChangeSubscriptionController(initial: {
  visible: boolean;
  workspaceCode?: string | null;
  assistantCode?: string | null;
}): SessionChangeSubscriptionController {
  let context = { ...initial };
  const listeners = new Set<() => void>();

  return {
    setContext(next) {
      const changed = context.visible !== next.visible
        || context.workspaceCode !== next.workspaceCode
        || context.assistantCode !== next.assistantCode;
      context = { ...next };
      if (changed) {
        for (const notify of listeners) notify();
      }
    },

    subscribe(sessionId, onChange) {
      if (typeof window === "undefined" || !sessionId) return () => {};
      let disposed = false;
      let dirtyWhileHidden = false;
      let lastFocusCatchupAt = 0;
      let unsubscribeSse: (() => void) | null = null;
      let subscribedKey = "";

      const emit = (event: ChatSessionChangeEvent) => {
        if (disposed) return;
        if (!context.visible) {
          dirtyWhileHidden = true;
          return;
        }
        onChange(event);
      };

      const ensureSse = () => {
        if (disposed || getServiceDataSource("chat") !== "api") {
          unsubscribeSse?.();
          unsubscribeSse = null;
          subscribedKey = "";
          return;
        }
        const assistantCode = context.assistantCode?.trim() || "";
        const workspaceCode = context.workspaceCode?.trim() || "";
        // Assistant SSE is kept open only while visible to conserve connections;
        // workspace SSE rides the existing SharedWorker connection.
        const nextKey = assistantCode
          ? (context.visible ? `assistant:${assistantCode}` : "")
          : workspaceCode
            ? `workspace:${workspaceCode}`
            : "";
        if (nextKey === subscribedKey) return;
        unsubscribeSse?.();
        unsubscribeSse = null;
        subscribedKey = nextKey;
        if (!nextKey) return;

        const subscribedAt = Date.now();
        const url = assistantCode
          ? buildApiUrl(assistantSessionsEventsEndpoint(assistantCode))
          : buildApiUrl(chatApiEndpoints.chatSessionGroupsEvents, { workspaceCode });
        const eventName = assistantCode ? "session-changed" : "session-groups-changed";
        unsubscribeSse = subscribeSharedEvent(url, eventName, (raw) => {
          const payload = parseSessionChangeSsePayload(raw);
          if (payload.reason === "connected") {
            if (Date.now() - subscribedAt < INITIAL_HANDSHAKE_SUPPRESS_MS) return;
            emit({ sessionId, kind: "resync" });
            return;
          }
          if (payload.reason === "lagged") {
            emit({ sessionId, kind: "resync" });
            return;
          }
          if (payload.sessionCode && payload.sessionCode !== sessionId) return;
          if (payload.kind === "metadata_changed") return;
          emit({
            sessionId,
            kind: payload.kind ?? "resync",
            runId: payload.runCode ?? null,
          });
        });
      };

      const handleContextChange = () => {
        if (disposed) return;
        ensureSse();
        if (context.visible && dirtyWhileHidden) {
          dirtyWhileHidden = false;
          onChange({ sessionId, kind: "resync" });
        }
      };

      const triggerFocusCatchup = () => {
        if (disposed || !context.visible) return;
        if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
        const now = Date.now();
        if (now - lastFocusCatchupAt < FOCUS_THROTTLE_MS) return;
        lastFocusCatchupAt = now;
        onChange({ sessionId, kind: "resync" });
      };

      const handleVisibilityChange = () => {
        if (typeof document !== "undefined" && document.visibilityState === "visible") {
          triggerFocusCatchup();
        }
      };

      const handleLocalResync = (event: Event) => {
        const target = (event as CustomEvent<{ sessionCode?: string }>).detail?.sessionCode;
        if (target && target !== sessionId) return;
        emit({ sessionId, kind: "resync" });
      };

      listeners.add(handleContextChange);
      ensureSse();
      window.addEventListener("focus", triggerFocusCatchup);
      document.addEventListener("visibilitychange", handleVisibilityChange);
      window.addEventListener(CHAT_SESSION_RESYNC_EVENT, handleLocalResync);

      return () => {
        disposed = true;
        listeners.delete(handleContextChange);
        unsubscribeSse?.();
        unsubscribeSse = null;
        window.removeEventListener("focus", triggerFocusCatchup);
        document.removeEventListener("visibilitychange", handleVisibilityChange);
        window.removeEventListener(CHAT_SESSION_RESYNC_EVENT, handleLocalResync);
      };
    },
  };
}
