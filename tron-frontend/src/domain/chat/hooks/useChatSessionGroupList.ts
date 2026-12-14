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
import { chatApiEndpoints } from "@/domain/chat/api";
import { restoreManagedChatSession } from "@/domain/admin/api/sessionManagementApi";
import type { ChatSession, ChatSessionGroup, CreateChatSessionInput, UpdateChatSessionInput } from "@/domain/chat/model";
import { requestApi } from "@/shared/api/httpClient";
import { rememberChatWorkspace } from "@/shared/api/chatWorkspaceScope";
import { notifyChatSessionsRemoved, type RemovedChatScope } from "@/shared/lib/shellEvents";
import { getServiceDataSource, useServiceQuery } from "@/shared/api/serviceConfig";

const recentlyCreatedSessions = new Map<string, ChatSession>();

export function rememberCreatedChatSession(session: ChatSession) {
  rememberChatWorkspace(session.sessionCode, session.workspaceCode);
  recentlyCreatedSessions.set(session.sessionCode, session);
}

export function notifyArchivedChatSessions(sessionCodes: string[], scope?: RemovedChatScope) {
  sessionCodes.forEach((sessionCode) => recentlyCreatedSessions.delete(sessionCode));
  notifyChatSessionsRemoved(sessionCodes, scope);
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
  const manualGroup = nextGroups.find(
    (group) => !group.taskCode && group.sourceType?.toUpperCase() === "MANUAL",
  );
  if (manualGroup) {
    manualGroup.sessions = [...sessionsToMerge, ...manualGroup.sessions];
    return nextGroups;
  }

  return [
    {
      taskCode: null,
      taskTitle: "Chat",
      sourceType: "Manual",
      sourceCode: null,
      sessions: sessionsToMerge,
    },
    ...nextGroups,
  ];
}

export function useChatSessionGroupList(workspaceCode: string, refreshKey = 0) {
  const groups = useServiceQuery<ChatSessionGroup[]>({
    apiInitialData: () => [],
    domain: "chat",
    enabled: Boolean(workspaceCode),
    endpoint: chatApiEndpoints.listChatSessionGroups,
    mockData: () => getChatSessionGroups(),
    deps: [workspaceCode],
    params: { workspaceCode },
    refreshKey,
  });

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
