import { useCallback, useEffect, useMemo, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { chatApiEndpoints } from "@/domain/chat/api";
import type { ChatSession } from "@/domain/chat/model";
import { CHAT_SESSION_GROUPS_QUERY_KEY, useChatSessionGroupList } from "@/domain/chat/hooks";
import { useProjectList } from "@/domain/project";
import { buildApiUrl } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { subscribeSharedEvent } from "@/shared/api/sharedEventStream";
import { parseSessionChangeSsePayload } from "@/domain/chat/api/sessionChangeSubscription";
import { reorderBySlots } from "@/shared/lib/reorderSlots";
import { CHAT_SESSIONS_REMOVED_EVENT } from "@/shared/lib/shellEvents";

/**
 * Chat sessions the sidebar may list in manual containers and reorder.
 * Capability-originated (PACK_PAGE) sessions behave like manual chats here;
 * the backend `Link::movable()` applies the same rule.
 */
function isSidebarMovableSource(sourceType: string | null | undefined) {
  const source = sourceType?.toUpperCase();
  return source === "MANUAL" || source === "PACK_PAGE";
}

export function useChatSidebarData(workspaceCode: string) {
  const queryClient = useQueryClient();
  const projects = useProjectList(workspaceCode);
  const [refreshKey, setRefreshKey] = useState(0);
  const [createdSessions, setCreatedSessions] = useState<ChatSession[]>([]);
  const [sessionOverrides, setSessionOverrides] = useState<Record<string, ChatSession>>({});
  const [optimisticSessionOrders, setOptimisticSessionOrders] = useState<Record<string, string[]>>({});
  const sessionGroups = useChatSessionGroupList(workspaceCode, refreshKey);
  useEffect(() => {
    if (!workspaceCode || getServiceDataSource("chat") !== "api") return;
    let timer: number | undefined;
    const url = buildApiUrl(chatApiEndpoints.chatSessionGroupsEvents, { workspaceCode });
    const unsubscribe = subscribeSharedEvent(url, "session-groups-changed", (raw) => {
      const payload = parseSessionChangeSsePayload(raw);
      if (payload.sessionCode && (payload.kind === "run_started" || payload.kind === "run_finished")) {
        void queryClient.invalidateQueries({ queryKey: ["sidebar-session-running", payload.sessionCode] });
        if (payload.kind === "run_finished") {
          void queryClient.invalidateQueries({ queryKey: ["sidebar-session-background-tasks", payload.sessionCode] });
        }
      }
      if (timer !== undefined) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        timer = undefined;
        void queryClient.invalidateQueries({ queryKey: [CHAT_SESSION_GROUPS_QUERY_KEY, workspaceCode] });
      }, 150);
    });
    return () => {
      if (timer !== undefined) window.clearTimeout(timer);
      unsubscribe();
    };
  }, [queryClient, workspaceCode]);
  useEffect(() => {
    setOptimisticSessionOrders({});
  }, [workspaceCode]);
  useEffect(() => {
    const refreshSessions = () => setRefreshKey((value) => value + 1);
    const handleSessionCreated = (event: Event) => {
      const session = (event as CustomEvent<ChatSession | undefined>).detail;
      if (!session) {
        refreshSessions();
        return;
      }
      setCreatedSessions((current) => [
        { ...session, sourceType: session.sourceType ?? "Manual" },
        ...current.filter((item) => item.sessionCode !== session.sessionCode),
      ]);
    };
    const handleSessionsRemoved = (event: Event) => {
      const sessionCodes = (event as CustomEvent<{ sessionCodes: string[] }>).detail?.sessionCodes;
      if (sessionCodes?.length) {
        const removed = new Set(sessionCodes);
        setCreatedSessions((current) => current.filter((session) => !removed.has(session.sessionCode)));
        setSessionOverrides((current) => {
          const next = { ...current };
          sessionCodes.forEach((sessionCode) => { delete next[sessionCode]; });
          return next;
        });
      }
      refreshSessions();
    };
    const handleSessionUpdated = (event: Event) => {
      const session = (event as CustomEvent<{ session?: ChatSession }>).detail?.session;
      if (session) {
        setSessionOverrides((current) => ({ ...current, [session.sessionCode]: session }));
        setCreatedSessions((current) => current.map((item) => item.sessionCode === session.sessionCode ? session : item));
        return;
      }
      refreshSessions();
    };
    const refreshProjectAndSessions = () => {
      projects.refresh();
      refreshSessions();
    };
    window.addEventListener("tron:chat-session-created", handleSessionCreated);
    window.addEventListener(CHAT_SESSIONS_REMOVED_EVENT, handleSessionsRemoved);
    window.addEventListener("tron:chat-session-updated", handleSessionUpdated);
    window.addEventListener("tron:project-created", refreshProjectAndSessions);
    return () => {
      window.removeEventListener("tron:chat-session-created", handleSessionCreated);
      window.removeEventListener(CHAT_SESSIONS_REMOVED_EVENT, handleSessionsRemoved);
      window.removeEventListener("tron:chat-session-updated", handleSessionUpdated);
      window.removeEventListener("tron:project-created", refreshProjectAndSessions);
    };
  }, [projects.refresh]);
  const sessions = useMemo(() => {
    const listedSessions = sessionGroups.flatMap((group) => group.sessions).map((session) => (
      sessionOverrides[session.sessionCode]
        ? { ...session, ...sessionOverrides[session.sessionCode] }
        : session
    ));
    const listedCodes = new Set(listedSessions.map((session) => session.sessionCode));
    return [
      ...createdSessions.filter((session) => (
        session.workspaceCode === workspaceCode && !listedCodes.has(session.sessionCode)
      )),
      ...listedSessions,
    ];
  }, [createdSessions, sessionGroups, sessionOverrides, workspaceCode]);
  useEffect(() => {
    const listedSessions = sessionGroups.flatMap((group) => group.sessions);
    if (!listedSessions.length) return;
    const listedByCode = new Map(listedSessions.map((session) => [session.sessionCode, session]));
    setSessionOverrides((current) => {
      let changed = false;
      const next = { ...current };
      Object.entries(current).forEach(([sessionCode, override]) => {
        const listed = listedByCode.get(sessionCode);
        if (listed && listed.agentCode === override.agentCode && listed.projectCode === override.projectCode
          && listed.directoryCode === override.directoryCode && listed.workingDirectoryCode === override.workingDirectoryCode
          && listed.title === override.title && listed.executionMode === override.executionMode && !!listed.planMode === !!override.planMode) {
          delete next[sessionCode];
          changed = true;
        }
      });
      return changed ? next : current;
    });
  }, [sessionGroups]);
  useEffect(() => {
    const listedCodes = new Set(
      sessionGroups.flatMap((group) => group.sessions.map((session) => session.sessionCode)),
    );
    if (createdSessions.some((session) => listedCodes.has(session.sessionCode))) {
      setCreatedSessions((current) => current.filter((session) => !listedCodes.has(session.sessionCode)));
    }
  }, [createdSessions, sessionGroups]);
  useEffect(() => {
    setOptimisticSessionOrders((current) => {
      const keys = Object.keys(current);
      if (!keys.length) return current;
      const manual = sessionGroups
        .flatMap((group) => group.sessions)
        .filter((session) => isSidebarMovableSource(session.sourceType));
      let changed = false;
      const next = { ...current };
      for (const key of keys) {
        const expected = current[key];
        const actual = manual
          .filter((session) => {
            if (key === "recent") return !session.projectCode && !session.directoryCode;
            if (key.startsWith("project:")) return session.projectCode === key.slice("project:".length);
            if (key.startsWith("directory:")) return session.directoryCode === key.slice("directory:".length);
            return false;
          })
          .map((session) => session.sessionCode)
          .filter((code) => expected.includes(code));
        if (actual.length === expected.length && actual.every((code, index) => code === expected[index])) {
          delete next[key];
          changed = true;
        }
      }
      return changed ? next : current;
    });
  }, [sessionGroups]);
  const applyOptimisticOrder = useCallback(
    (containerKey: string, items: ChatSession[]) => {
      const orderedCodes = optimisticSessionOrders[containerKey];
      if (!orderedCodes?.length) return items;
      return reorderBySlots(items, (session) => session.sessionCode, orderedCodes);
    },
    [optimisticSessionOrders],
  );
  const setOptimisticSessionOrder = useCallback((containerKey: string, sessionCodes: string[] | null) => {
    setOptimisticSessionOrders((current) => {
      if (!sessionCodes) {
        if (!(containerKey in current)) return current;
        const next = { ...current };
        delete next[containerKey];
        return next;
      }
      return { ...current, [containerKey]: sessionCodes };
    });
  }, []);
  const sessionsByProject = useMemo(() => {
    const entries = sessions
      .filter((session) => isSidebarMovableSource(session.sourceType));
    return new Map(
      projects.projects.map((project) => {
        const containerSessions = entries.filter(
          (session) => session.projectCode === project.projectCode
        );
        return [
          project.projectCode,
          applyOptimisticOrder(`project:${project.projectCode}`, containerSessions),
        ];
      })
    );
  }, [applyOptimisticOrder, projects.projects, sessions]);
  const recentSessions = useMemo(() => {
    const entries = sessions
      .filter(
        (session) =>
          isSidebarMovableSource(session.sourceType) &&
          !session.projectCode && !session.directoryCode,
      );
    return applyOptimisticOrder("recent", entries);
  }, [applyOptimisticOrder, sessions]);
  const sessionsByDirectory = useMemo(() => {
    const grouped = new Map<string, ChatSession[]>();
    sessions.forEach((session) => {
      if (!isSidebarMovableSource(session.sourceType) || !session.directoryCode) return;
      const entries = grouped.get(session.directoryCode) ?? [];
      entries.push(session);
      grouped.set(session.directoryCode, entries);
    });
    const result = new Map<string, ChatSession[]>();
    grouped.forEach((entries, directoryCode) => {
      result.set(directoryCode, applyOptimisticOrder(`directory:${directoryCode}`, entries));
    });
    return result;
  }, [applyOptimisticOrder, sessions]);
  return {
    ...projects,
    recentSessions,
    sessionsByProject,
    sessionsByDirectory,
    optimisticSessionOrders,
    setOptimisticSessionOrder,
    refreshSessions: useCallback(() => setRefreshKey((value) => value + 1), []),
  };
}
