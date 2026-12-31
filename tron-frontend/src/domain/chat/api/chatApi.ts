import { requestApi, type ApiRequestOptions } from "@/shared/api/httpClient";

export const chatApiEndpoints = {
  getSessionDirectoryContext: "GET /api/v1/chats/sessions/directory-context?sessionCode={sessionCode}",
  getSessionWorkspaces: "GET /api/v1/chats/sessions/workspaces",
  listChatSessionGroups: "GET /api/v1/chats/session-groups?workspaceCode={workspaceCode}",
  chatSessionGroupsEvents: "/api/v1/chats/session-groups/events",
  archiveChatSession: "POST /api/v1/chats/sessions/{sessionCode}/archive",
  deleteChatSession: "DELETE /api/v1/chats/sessions/{sessionCode}",
  createChatSession: "POST /api/v1/chats/sessions",
  branchChatSession: "POST /api/v1/chats/sessions/{sessionCode}/branch",
  reorderChatSessions: "PUT /api/v1/chats/sessions/reorder",
  downloadChatSessionAttachment: "GET /api/v1/chats/sessions/{sessionCode}/attachments/{attachmentCode}",
  updateChatSession: "PATCH /api/v1/chats/sessions/{sessionCode}",
  listChatMessages: "GET /api/v1/chats/sessions/{sessionCode}/messages",
  readChatUsageSummary: "GET /api/v1/chats/sessions/{sessionCode}/usage-summary",
  listChatUserInputRequests: "GET /api/v1/chats/sessions/{sessionCode}/user-input-requests",
  getChatSessionTodos: "GET /api/v1/chats/sessions/get-todos?sessionCode={sessionCode}",
  getChatContextDetail: "GET /api/v1/chats/sessions/get-context-detail?sessionCode={sessionCode}&blockCode={blockCode}",
  getLatestChatCompaction: "GET /api/v1/chats/sessions/get-latest-compaction?sessionCode={sessionCode}",
  createChatCompaction: "POST /api/v1/chats/sessions/create-compaction",
  getChatSessionGoal: "GET /api/v1/chats/sessions/get-goal?sessionCode={sessionCode}",
  getChatSessionLatestGoal: "GET /api/v1/chats/sessions/get-latest-goal?sessionCode={sessionCode}",
  setChatSessionGoal: "POST /api/v1/chats/sessions/set-goal",
  updateChatSessionGoal: "POST /api/v1/chats/sessions/update-goal",
  pauseChatSessionGoal: "POST /api/v1/chats/sessions/pause-goal",
  resumeChatSessionGoal: "POST /api/v1/chats/sessions/resume-goal",
  cancelChatSessionGoal: "POST /api/v1/chats/sessions/cancel-goal",
  clearChatSessionGoal: "POST /api/v1/chats/sessions/clear-goal",
  getActiveChatRun: "GET /api/v1/chats/sessions/get-active-run?sessionCode={sessionCode}",
  steerChatMessage: "POST /api/v1/chats/sessions/steer-message",
  stopChatRun: "POST /api/v1/chats/sessions/stop-run",
  sendChatMessage: "POST /api/v1/chats/sessions/{sessionCode}/messages",
  streamChatMessage: "POST /api/v1/chats/sessions/{sessionCode}/messages/stream",
  answerChatUserInput: "POST /api/v1/chats/sessions/{sessionCode}/user-input-requests/{requestCode}/answers/stream",
  uploadChatSessionAttachment: "POST /api/v1/chats/sessions/{sessionCode}/attachments",
  listAguiEvents: "GET /api/v1/agents/agui/streams/{streamKey}/events",
  listAguiProtocolEvents: "GET /api/v1/agents/agui/streams/{streamKey}/protocol-events",
} as const;

/** Usage and model of one finished model step. */
export interface ChatStepUsage {
  stepId: string;
  runId: string;
  model: string | null;
  inputTokens: number;
  outputTokens: number;
  cachedInputTokens: number | null;
  reasoningTokens: number | null;
  finishedAtMs: number | null;
}

/**
 * `usage-summary`: the aggregated usage of every committed model step of a
 * session, so clients render totals and cache-hit rates without paging the
 * history. The totals cover every step; `latest` is the most recent one.
 */
export interface ChatUsageSummary {
  inputTokens: number;
  outputTokens: number;
  /** Sums over the steps that reported them; 0 when no step did. */
  cachedInputTokens: number;
  reasoningTokens: number;
  /** Finished model steps that reported usage. */
  steps: number;
  /** The most recent finished model step; null when no step reported usage. */
  latest: ChatStepUsage | null;
}

/**
 * Committed usage of an ordinary chat session; `null` when no step reported
 * usage. The route is workspace-scoped: pass the session's workspace when it
 * is known, otherwise the shared client adds the remembered one.
 */
export async function readChatUsageSummary(
  sessionCode: string,
  options: { workspaceCode?: string | null; signal?: AbortSignal } = {},
): Promise<ChatUsageSummary | null> {
  return requestApi<ChatUsageSummary | null>(chatApiEndpoints.readChatUsageSummary, {
    pathParams: { sessionCode },
    queryParams: options.workspaceCode ? { workspaceCode: options.workspaceCode } : undefined,
    signal: options.signal,
  });
}
