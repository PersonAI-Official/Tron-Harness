import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { chatApiEndpoints } from "@/domain/chat/api";
import type { ChatSession, ChatSessionGroup } from "@/domain/chat/model";
import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { CHAT_SESSIONS_REMOVED_EVENT } from "@/shared/lib/shellEvents";
import { getChatActiveRun } from "@/domain/chat/hooks/useChatMessageListBySession";
import { getCompletedSessionRunKey, useSessionReadStore } from "./sessionReadStore";

export type SessionVisualStatus =
  | "waiting-approval"
  | "waiting-answer"
  | "running"
  | "error"
  | "completed-unread"
  | "background-tasks"
  | "completed-read";

interface WorkspaceSessionStatusEntry {
  lastRunCode: string | null;
  lastRunStatus: string | null;
  updatedAt: string;
  pendingAnswer: boolean;
  pendingApproval: boolean;
}

const WORKSPACE_STATUS_QUERY_KEY = "sidebar-session-workspace-status";

/** Observe visible sidebar sessions independently of the currently open chat. */
export function useSessionActivity(session: ChatSession, active: boolean, actionOpen: boolean) {
  const { sessionCode, workspaceCode, lastRunCode, lastRunStatus, updatedAt } = session;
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
  const runningQuery = useQuery({
    queryKey: ["sidebar-session-running", sessionCode],
    queryFn: async ({ signal }) => Boolean((await getChatActiveRun(sessionCode, signal)).activeRun),
    enabled,
    refetchOnWindowFocus: true,
    refetchInterval: 3000,
    staleTime: 0,
    retry: false,
  });

  // Share one workspace snapshot across all visible rows: captures pending approvals
  // (native tool/command/MCP approvals + draft plans), pending answers, and latest run status.
  const workspaceStatusQuery = useQuery({
    queryKey: [WORKSPACE_STATUS_QUERY_KEY, workspaceCode],
    queryFn: async ({ signal }) => {
      const groups = await requestApi<ChatSessionGroup[]>(chatApiEndpoints.listChatSessionGroups, {
        queryParams: { workspaceCode: workspaceCode! },
        signal,
      });
      const answerCodes = new Set<string>();
      const approvalCodes = new Set<string>();
      const allSessions: ChatSession[] = [];
      for (const group of groups) {
        for (const code of group.pendingUserInputSessionCodes ?? []) answerCodes.add(code);
        for (const code of group.pendingApprovalSessionCodes ?? []) approvalCodes.add(code);
        for (const item of group.sessions) allSessions.push(item);
      }
      useSessionReadStore.getState().seedWorkspaceBaseline(workspaceCode!, allSessions);
      const byCode = new Map<string, WorkspaceSessionStatusEntry>();
      for (const item of allSessions) {
        const pendingApproval = approvalCodes.has(item.sessionCode);
        const pendingAnswer = answerCodes.has(item.sessionCode)
          || (!pendingApproval && item.lastRunStatus === "AWAITING_USER_INPUT");
        byCode.set(item.sessionCode, {
          lastRunCode: item.lastRunCode ?? null,
          lastRunStatus: item.lastRunStatus ?? null,
          updatedAt: item.updatedAt,
          pendingAnswer,
          pendingApproval,
        });
      }
      return byCode;
    },
    select: (byCode) => byCode.get(sessionCode) ?? null,
    enabled: enabled && Boolean(workspaceCode) && getServiceDataSource("chat") === "api",
    refetchOnWindowFocus: true,
    refetchInterval: 3000,
    staleTime: 2500,
    retry: false,
  });

  const snapshot = workspaceStatusQuery.data;
  const effectiveLastRunStatus = snapshot?.lastRunStatus ?? lastRunStatus ?? null;
  const effectiveLastRunCode = snapshot?.lastRunCode ?? lastRunCode ?? null;
  const effectiveUpdatedAt = snapshot?.updatedAt ?? updatedAt;

  const running = runningQuery.data ?? false;
  const rawPendingApproval = snapshot?.pendingApproval ?? false;
  const rawPendingAnswer = snapshot?.pendingAnswer ?? (!rawPendingApproval && effectiveLastRunStatus === "AWAITING_USER_INPUT");

  // While a run is actively executing (e.g. revising a draft plan before the next
  // snapshot arrives), prefer "running" unless the run itself is paused waiting on input.
  const pausedForUser = !running || effectiveLastRunStatus === "AWAITING_USER_INPUT";
  const awaitingApproval = rawPendingApproval && pausedForUser;
  const awaitingAnswer = !awaitingApproval && rawPendingAnswer && pausedForUser;
  const errored = !awaitingApproval && !awaitingAnswer && !running && effectiveLastRunStatus === "FAILED";
  const endedNormally = !awaitingApproval && !awaitingAnswer && !running && !errored;

  // Only poll background tasks for sessions that ended normally; non-ended states never show them.
  const backgroundTasksQuery = useQuery({
    queryKey: ["sidebar-session-background-tasks", sessionCode],
    queryFn: async ({ signal }) => {
      const items = await requestApi<unknown[]>(`/api/v1/chats/sessions/${encodeURIComponent(sessionCode)}/commands`, { signal });
      return Array.isArray(items) && items.length > 0;
    },
    enabled: enabled && endedNormally,
    refetchOnWindowFocus: true,
    refetchInterval: 5000,
    staleTime: 0,
    retry: false,
  });

  const hasBackgroundTasks = endedNormally && Boolean(backgroundTasksQuery.data);
  const completedRunKey = endedNormally
    ? getCompletedSessionRunKey(effectiveLastRunStatus, effectiveLastRunCode, effectiveUpdatedAt)
    : null;

  const seenRunKey = useSessionReadStore((state) => state.seenRunBySession[sessionCode]);
  const workspaceSeeded = useSessionReadStore((state) => (
    workspaceCode ? Boolean(state.initializedWorkspaces[workspaceCode]) : true
  ));
  const markSessionRead = useSessionReadStore((state) => state.markSessionRead);

  // If the user is actively viewing this session, mark completed runs read immediately.
  useEffect(() => {
    if (active && completedRunKey) {
      markSessionRead(sessionCode, completedRunKey);
    }
  }, [active, completedRunKey, markSessionRead, sessionCode]);

  const markReadNow = useCallback(() => {
    if (completedRunKey) {
      markSessionRead(sessionCode, completedRunKey);
    }
  }, [completedRunKey, markSessionRead, sessionCode]);

  const unread = Boolean(
    endedNormally
      && completedRunKey
      && !active
      && workspaceSeeded
      && seenRunKey !== completedRunKey,
  );

  let visualStatus: SessionVisualStatus;
  if (awaitingApproval) {
    visualStatus = "waiting-approval";
  } else if (awaitingAnswer) {
    visualStatus = "waiting-answer";
  } else if (running) {
    visualStatus = "running";
  } else if (errored) {
    visualStatus = "error";
  } else if (hasBackgroundTasks) {
    visualStatus = "background-tasks";
  } else if (unread) {
    visualStatus = "completed-unread";
  } else {
    visualStatus = "completed-read";
  }

  return {
    rowRef,
    running,
    awaitingApproval,
    awaitingAnswer,
    errored,
    unread,
    hasBackgroundTasks,
    visualStatus,
    markReadNow,
  };
}

/** One listener for the shell, even when a session appears in multiple groups. */
export function useSessionActivityEvents() {
  const client = useQueryClient();
  useEffect(() => {
    const onRunState = (event: Event) => {
      const detail = (event as CustomEvent<{ sessionCode?: string; active?: boolean }>).detail;
      if (!detail?.sessionCode || typeof detail.active !== "boolean") return;
      const { sessionCode } = detail;
      // Cancel an older poll so it cannot overwrite the newer runtime signal.
      void client.cancelQueries({ queryKey: ["sidebar-session-running", sessionCode] });
      client.setQueryData(["sidebar-session-running", sessionCode], detail.active);
      void client.invalidateQueries({ queryKey: [WORKSPACE_STATUS_QUERY_KEY] });
      if (!detail.active) {
        void client.invalidateQueries({ queryKey: ["sidebar-session-background-tasks", sessionCode] });
      }
    };
    const onSessionUpdated = () => {
      void client.invalidateQueries({ queryKey: [WORKSPACE_STATUS_QUERY_KEY] });
    };
    const onSessionsRemoved = (event: Event) => {
      const sessionCodes = (event as CustomEvent<{ sessionCodes?: string[] }>).detail?.sessionCodes;
      if (sessionCodes?.length) {
        useSessionReadStore.getState().forgetSessions(sessionCodes);
      }
    };
    window.addEventListener("tron:chat-session-run-state", onRunState);
    window.addEventListener("tron:chat-session-updated", onSessionUpdated);
    window.addEventListener(CHAT_SESSIONS_REMOVED_EVENT, onSessionsRemoved);
    return () => {
      window.removeEventListener("tron:chat-session-run-state", onRunState);
      window.removeEventListener("tron:chat-session-updated", onSessionUpdated);
      window.removeEventListener(CHAT_SESSIONS_REMOVED_EVENT, onSessionsRemoved);
    };
  }, [client]);
}
