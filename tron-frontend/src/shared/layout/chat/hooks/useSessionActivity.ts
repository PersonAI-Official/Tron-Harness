import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { chatApiEndpoints } from "@/domain/chat/api";
import type { ChatSession, ChatSessionGroup } from "@/domain/chat/model";
import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { getChatActiveRun } from "@/domain/chat/hooks/useChatMessageListBySession";

/** Observe visible sidebar sessions independently of the currently open chat. */
export function useSessionActivity(session: ChatSession, actionOpen: boolean) {
  const { sessionCode, workspaceCode, lastRunStatus } = session;
  const rowRef = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(() => typeof IntersectionObserver === "undefined");
  useEffect(() => {
    if (!rowRef.current || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((entries) => {
      setVisible(entries[entries.length - 1].isIntersecting);
    });
    observer.observe(rowRef.current);
    return () => observer.disconnect();
  }, []);

  // A portalled action can outlive its row's visibility. Keep its guards fresh.
  const enabled = Boolean(sessionCode) && (visible || actionOpen);
  const query = useQuery({
    queryKey: ["sidebar-session-running", sessionCode],
    queryFn: async ({ signal }) => Boolean((await getChatActiveRun(sessionCode, signal)).activeRun),
    enabled,
    refetchOnWindowFocus: true,
    refetchInterval: 3000,
    staleTime: 0,
    retry: false,
  });
  // Native approvals pause the run without creating an ask_user question card.
  // Share the workspace snapshot across visible rows and repeated sessions.
  const pending = useQuery({
    queryKey: ["sidebar-session-awaiting-input", workspaceCode],
    queryFn: async ({ signal }) => {
      const groups = await requestApi<ChatSessionGroup[]>(chatApiEndpoints.listChatSessionGroups, {
        queryParams: { workspaceCode: workspaceCode! },
        signal,
      });
      const codes = new Set<string>();
      for (const group of groups) {
        for (const code of group.pendingUserInputSessionCodes ?? []) codes.add(code);
        for (const item of group.sessions) {
          if (item.lastRunStatus === "AWAITING_USER_INPUT") codes.add(item.sessionCode);
        }
      }
      return codes;
    },
    select: (codes) => codes.has(sessionCode),
    enabled: enabled && Boolean(workspaceCode) && getServiceDataSource("chat") === "api",
    refetchOnWindowFocus: true,
    refetchInterval: 3000,
    staleTime: 2500,
    retry: false,
  });

  const backgroundTasksQuery = useQuery({
    queryKey: ["sidebar-session-background-tasks", sessionCode],
    queryFn: async ({ signal }) => {
      const items = await requestApi<unknown[]>(`/api/v1/chats/sessions/${encodeURIComponent(sessionCode)}/commands`, { signal });
      return Array.isArray(items) && items.length > 0;
    },
    enabled,
    refetchOnWindowFocus: true,
    refetchInterval: 5000,
    staleTime: 0,
    retry: false,
  });

  return {
    rowRef,
    running: query.data ?? false,
    awaitingInput: pending.data ?? (lastRunStatus === "AWAITING_USER_INPUT"),
    hasBackgroundTasks: Boolean(backgroundTasksQuery.data),
  };
}

/** One listener for the shell, even when a session appears in multiple groups. */
export function useSessionActivityEvents() {
  const client = useQueryClient();
  useEffect(() => {
    const update = (event: Event) => {
      const detail = (event as CustomEvent<{ sessionCode?: string; active?: boolean }>).detail;
      if (!detail?.sessionCode || typeof detail.active !== "boolean") return;
      const { sessionCode } = detail;
      // Cancel an older poll so it cannot overwrite the newer runtime signal.
      void client.cancelQueries({ queryKey: ["sidebar-session-running", sessionCode] });
      client.setQueryData(["sidebar-session-running", sessionCode], detail.active);
      void client.invalidateQueries({ queryKey: ["sidebar-session-awaiting-input"] });
    };
    window.addEventListener("tron:chat-session-run-state", update);
    return () => window.removeEventListener("tron:chat-session-run-state", update);
  }, [client]);
}
