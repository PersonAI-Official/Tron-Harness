import { requestApi } from "@/shared/api/httpClient";
import type { ChatSession } from "../model";

export type ChatSessionMoveTarget =
  | { placement: "Quick" }
  | { placement: "Topic"; projectCode: string }
  | { placement: "Directory"; directoryCode: string };

export function moveChatSession(sessionCode: string, workspaceCode: string, target: ChatSessionMoveTarget) {
  const body = target.placement === "Topic"
    ? { placement: "Topic", projectCode: target.projectCode }
    : target.placement === "Directory"
      ? { placement: "Directory", directoryCode: target.directoryCode }
      : { placement: "Quick" };
  return requestApi<ChatSession>("PUT /api/v1/chats/sessions/{sessionCode}/placement", {
    pathParams: { sessionCode }, queryParams: { workspaceCode }, body,
  });
}

export function setChatWorkingDirectory(sessionCode: string, workspaceCode: string, directoryCode: string | null) {
  return requestApi<ChatSession>("PUT /api/v1/chats/sessions/{sessionCode}/working-directory", {
    pathParams: { sessionCode }, queryParams: { workspaceCode }, body: { directoryCode },
  });
}
