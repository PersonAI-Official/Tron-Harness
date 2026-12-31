import {
  archiveMockChatSession,
  branchMockChatSession,
  createMockChatSession,
  deleteMockChatSession,
  getChatSessionGroups,
  reorderMockChatSessions,
  restoreMockChatSession,
  updateMockChatSession,
} from "@/domain/chat/mock/data";
import { useEffect, useMemo } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { chatApiEndpoints } from "@/domain/chat/api";
import { restoreManagedChatSession } from "@/domain/admin/api/sessionManagementApi";
import type { ChatSession, ChatSessionGroup, CreateChatSessionInput, UpdateChatSessionInput } from "@/domain/chat/model";
import { requestApi } from "@/shared/api/httpClient";
import { rememberChatWorkspace } from "@/shared/api/chatWorkspaceScope";
import { notifyChatSessionsRemoved, type RemovedChatScope } from "@/shared/lib/shellEvents";
import { getServiceDataSource } from "@/shared/api/serviceConfig";

export const CHAT_SESSION_GROUPS_QUERY_KEY = "chat-session-groups";

const recentlyCreatedSessions = new Map<string, ChatSession>();

export function rememberCreatedChatSession(session: ChatSession) {
  rememberChatWorkspace(session.sessionCode, session.workspaceCode);
  recentlyCreatedSessions.set(session.sessionCode, session);
}

export function notifyArchivedChatSessions(sessionCodes: string[], scope?: RemovedChatScope) {
  sessionCodes.forEach((sessionCode) => recentlyCreatedSessions.delete(sessionCode));
  notifyChatSessionsRemoved(sessionCodes, scope);
}

function optimisticGroupKey(
  session: Pick<ChatSession, "sourceType" | "sourceCode" | "taskCode">,
) {
  return [
    (session.sourceType ?? "Manual").toUpperCase(),
    session.sourceCode ?? "",
    session.taskCode ?? "",
  ].join("\u0000");
}

function groupSessionKey(group: ChatSessionGroup) {
  const first = group.sessions[0];
  return optimisticGroupKey({
    sourceType: group.sourceType ?? first?.sourceType,
    sourceCode: group.sourceCode ?? first?.sourceCode,
    taskCode: group.taskCode ?? first?.taskCode,
  });
}

function mergeRecentlyCreatedSessions(
  groups: ChatSessionGroup[],
  workspaceCode: string,
) {
  const pendingSessions = [...recentlyCreatedSessions.values()].filter(
    (session) => session.workspaceCode === workspaceCode,
  );
  if (!pendingSessions.length) return groups;

  const listedCodes = new Set(groups.flatMap((group) => group.sessions.map((session) => session.sessionCode)));
  const sessionsToMerge = pendingSessions.filter((session) => !listedCodes.has(session.sessionCode));
  if (!sessionsToMerge.length) return groups;

  const nextGroups = groups.map((group) => ({
    ...group,
    sessions: [...group.sessions],
  }));
  // Match the backend grouping key: source type + source code + task code.
  // This keeps optimistic PACK_PAGE (capability-originated) sessions in their
  // own group instead of folding them into the manual chat group.
  // Unmatched sessions must also be bucketed by that key: sessions from
  // different source/task groups must never be mixed into one optimistic group.
  const unmatchedByKey = new Map<string, ChatSession[]>();
  for (const session of sessionsToMerge) {
    const key = optimisticGroupKey(session);
    const target = nextGroups.find((group) => groupSessionKey(group) === key);
    if (target) target.sessions.unshift(session);
    else {
      const bucket = unmatchedByKey.get(key);
      if (bucket) bucket.push(session);
      else unmatchedByKey.set(key, [session]);
    }
  }
  if (!unmatchedByKey.size) return nextGroups;

  const newGroups: ChatSessionGroup[] = [...unmatchedByKey.values()].map((sessions) => {
    const first = sessions[0]!;
    return {
      taskCode: first.taskCode ?? null,
      taskTitle: first.taskCode
        ?? (first.sourceType?.toUpperCase() === "PACK_PAGE" ? (first.sourceCode ?? "Chat") : "Chat"),
      sourceType: first.sourceType ?? "Manual",
      sourceCode: first.sourceCode ?? null,
      sessions,
    };
  });
  return [
    ...newGroups,
    ...nextGroups,
  ];
}

export function useChatSessionGroupList(workspaceCode: string, refreshKey = 0) {
  const queryClient = useQueryClient();
  const isApi = getServiceDataSource("chat") === "api";
  const query = useQuery<ChatSessionGroup[]>({
    queryKey: [CHAT_SESSION_GROUPS_QUERY_KEY, workspaceCode],
    queryFn: ({ signal }) => (
      isApi
        ? requestApi<ChatSessionGroup[]>(chatApiEndpoints.listChatSessionGroups, {
            queryParams: { workspaceCode },
            signal,
          })
        : Promise.resolve(getChatSessionGroups())
    ),
    enabled: Boolean(workspaceCode),
    refetchOnWindowFocus: isApi,
    staleTime: isApi ? 2500 : Infinity,
    retry: false,
  });
  useEffect(() => {
    if (refreshKey > 0 && workspaceCode) {
      void queryClient.invalidateQueries({ queryKey: [CHAT_SESSION_GROUPS_QUERY_KEY, workspaceCode] });
    }
  }, [queryClient, refreshKey, workspaceCode]);
  const groups = query.data ?? [];

  const mergedGroups = useMemo(
    () => {
      // A query can still hold the previous space's data for one render.
      const scopedGroups = groups.map((group) => ({
        ...group, sessions: group.sessions.filter((session) => session.workspaceCode === workspaceCode),
      })).filter((group) => group.sessions.length > 0);
      const merged = mergeRecentlyCreatedSessions(scopedGroups, workspaceCode);
      merged.forEach((group) => group.sessions.forEach((session) => rememberChatWorkspace(session.sessionCode, session.workspaceCode)));
      return merged;
    },
    [groups, workspaceCode],
  );

  useEffect(() => {
    const listedCodes = new Set(groups.flatMap((group) => group.sessions.map((session) => session.sessionCode)));
    listedCodes.forEach((sessionCode) => recentlyCreatedSessions.delete(sessionCode));
  }, [groups]);

  return mergedGroups;
}

export async function branchChatSession(sessionCode: string, messageCode: string): Promise<ChatSession> {
  const session = getServiceDataSource("chat") === "mock"
    ? branchMockChatSession(sessionCode, messageCode)
    : await requestApi<ChatSession>(chatApiEndpoints.branchChatSession, {
        body: { messageCode },
        pathParams: { sessionCode },
      });

  rememberCreatedChatSession(session);
  return session;
}

export async function createChatSession(input: CreateChatSessionInput): Promise<ChatSession> {
  let session: ChatSession;
  if (getServiceDataSource("chat") === "mock") {
    session = createMockChatSession(input);
  } else {
    session = await requestApi<ChatSession>(chatApiEndpoints.createChatSession, {
      body: input,
    });
  }

  rememberCreatedChatSession(session);
  return session;
}

export async function archiveChatSession(sessionCode: string): Promise<ChatSession> {
  if (getServiceDataSource("chat") === "mock") {
    const archived = archiveMockChatSession(sessionCode);
    notifyArchivedChatSessions([sessionCode]);
    return archived;
  }

  const archived = await requestApi<ChatSession>(chatApiEndpoints.archiveChatSession, {
    pathParams: { sessionCode },
  });
  notifyArchivedChatSessions([sessionCode]);
  return archived;
}

export async function deleteChatSession(sessionCode: string): Promise<void> {
  if (getServiceDataSource("chat") === "mock") {
    deleteMockChatSession(sessionCode);
    recentlyCreatedSessions.delete(sessionCode);
    notifyChatSessionsRemoved([sessionCode]);
    return;
  }

  await requestApi(chatApiEndpoints.deleteChatSession, {
    pathParams: { sessionCode },
  });
  recentlyCreatedSessions.delete(sessionCode);
  notifyChatSessionsRemoved([sessionCode]);
}

export async function restoreChatSession(sessionCode: string): Promise<void> {
  const session = getServiceDataSource("chat") === "mock"
    ? restoreMockChatSession(sessionCode)
    : await restoreManagedChatSession(sessionCode);
  window.dispatchEvent(new Event("tron:directories-changed"));
  window.dispatchEvent(new Event("tron:project-created"));
  window.dispatchEvent(new CustomEvent("tron:chat-session-updated", {
    detail: { workspaceCode: session.workspaceCode, sessionCode: session.sessionCode },
  }));
}

export function reorderChatSessions(workspaceCode: string, sessionCodes: string[]): Promise<void> {
  if (getServiceDataSource("chat") === "mock") {
    reorderMockChatSessions(workspaceCode, sessionCodes);
    return Promise.resolve();
  }
  return requestApi<void>(chatApiEndpoints.reorderChatSessions, {
    body: { workspaceCode, sessionCodes },
  });
}

export function updateChatSession(sessionCode: string, input: UpdateChatSessionInput): Promise<ChatSession> {
  if (getServiceDataSource("chat") === "mock") {
    return Promise.resolve(updateMockChatSession(sessionCode, input));
  }

  return requestApi<ChatSession>(chatApiEndpoints.updateChatSession, {
    body: input,
    pathParams: { sessionCode },
  });
}
