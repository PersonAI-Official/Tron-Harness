import { useQuery } from "@tanstack/react-query";
import { useEffect, useMemo, useRef } from "react";
import { useTabVisibility } from "@/components/editable-tabs";
import { useProfileStore } from "@/store/profileStore";
import { getAssistantThreadUsageSummary } from "@/domain/assistant/api/assistantApi";
import { readChatUsageSummary } from "../api/chatApi";
import {
  chatUsageFromSummary,
  latestChatUsageFromSummary,
  type ChatUsageSummaryView,
} from "../model/chatHistoryUsage";

export const chatUsageSummaryKey = (sessionCode: string, userCode: string, assistantCode?: string) =>
  ["chat-usage-summary", userCode, sessionCode, assistantCode] as const;

/** Poll of the committed steps while a run is active. */
const ACTIVE_RUN_POLL_MS = 2_000;
/** The last step of a run commits just before the run ends; read again once it landed. */
const FINAL_COMMIT_GRACE_MS = 2_000;

interface ChatHistoryUsageOptions {
  /** A PersonAI thread: the assistant route serves its summary and needs no workspace. */
  assistantCode?: string;
  enabled?: boolean;
  /** Fixed poll interval; `false` disables polling. Default: poll while `running`. */
  refreshInterval?: number | false;
  /** The active run of this session: steps commit while it runs and once more when it ends. */
  running?: boolean;
  /** Workspace of an ordinary session; scopes the chat route like the other chat calls. */
  workspaceCode?: string | null;
}

/**
 * Token usage of a session's committed model steps, read from `usage-summary`
 * instead of paging the whole history. PersonAI threads use the assistant
 * route. One cache entry per session: the context panel and the composer
 * indicator share a single read. `view` stays null while the summary is
 * unavailable so callers can keep their live-only fallbacks.
 */
export function useChatHistoryUsage(
  sessionCode: string,
  {
    assistantCode, enabled = true, refreshInterval, running = false, workspaceCode = null,
  }: ChatHistoryUsageOptions = {},
) {
  const userCode = useProfileStore((state) => state.session?.user.userCode ?? "");
  const visible = useTabVisibility();
  const active = Boolean(userCode && sessionCode) && enabled && visible;
  const query = useQuery({
    queryKey: chatUsageSummaryKey(sessionCode, userCode, assistantCode),
    enabled: active,
    queryFn: ({ signal }) => (assistantCode
      ? getAssistantThreadUsageSummary(assistantCode, sessionCode, signal)
      : readChatUsageSummary(sessionCode, { workspaceCode, signal })),
    gcTime: 0,
    staleTime: 0,
    refetchOnMount: "always",
    refetchInterval: refreshInterval ?? (running && active ? ACTIVE_RUN_POLL_MS : false),
    retry: false,
  });
  const data = query.data;
  const view = useMemo<ChatUsageSummaryView | null>(() => (data === undefined ? null : {
    usage: chatUsageFromSummary(data),
    latestUsage: latestChatUsageFromSummary(data),
  }), [data]);
  // Polling stops with the run, and the read in flight may predate the commit
  // of its last step: read again when the run ends, and once more after the
  // final commit lands. The ref keeps the effect bound to the run state alone.
  const wasRunning = useRef(running);
  const refetchRef = useRef(query.refetch);
  refetchRef.current = query.refetch;
  useEffect(() => {
    const finished = wasRunning.current && !running;
    wasRunning.current = running;
    if (!finished) return;
    void refetchRef.current();
    const timer = window.setTimeout(() => void refetchRef.current(), FINAL_COMMIT_GRACE_MS);
    return () => window.clearTimeout(timer);
  }, [running]);
  return {
    view,
    loading: !view && query.isPending && query.isFetching,
    error: query.error,
    refetch: query.refetch,
  };
}
