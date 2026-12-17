import { requestApi } from "@/shared/api/httpClient";
import type {
  ApproveChatSessionPlanResponse,
  ChatSessionArtifactItem,
  ChatSessionPlanDetail,
} from "../model/ChatSessionPlan";

export const chatPlanApiEndpoints = {
  getSessionPlan: "GET /api/v1/chats/sessions/{sessionCode}/plan",
  approveSessionPlan: "POST /api/v1/chats/sessions/{sessionCode}/plan/approve",
  listSessionArtifacts: "GET /api/v1/chats/sessions/{sessionCode}/artifacts",
} as const;

export async function getSessionPlan(
  sessionCode: string,
  signal?: AbortSignal,
): Promise<ChatSessionPlanDetail | null> {
  const data = await requestApi<{ plan: ChatSessionPlanDetail | null }>(
    chatPlanApiEndpoints.getSessionPlan,
    { pathParams: { sessionCode }, signal },
  );
  return data?.plan ?? null;
}

export async function approveSessionPlan(
  sessionCode: string,
  expectedRevision?: number,
  signal?: AbortSignal,
): Promise<ApproveChatSessionPlanResponse> {
  return requestApi<ApproveChatSessionPlanResponse>(
    chatPlanApiEndpoints.approveSessionPlan,
    {
      pathParams: { sessionCode },
      body: expectedRevision === undefined ? {} : { expectedRevision },
      signal,
    },
  );
}

export async function listSessionArtifacts(
  sessionCode: string,
  signal?: AbortSignal,
): Promise<ChatSessionArtifactItem[]> {
  const data = await requestApi<{ items: ChatSessionArtifactItem[] }>(
    chatPlanApiEndpoints.listSessionArtifacts,
    { pathParams: { sessionCode }, signal },
  );
  return data?.items ?? [];
}
