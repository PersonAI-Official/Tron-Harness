import { requestApi } from "@/shared/api/httpClient";
import {
  normalizeMcpElicitation,
  type McpElicitationInteraction,
} from "@/domain/chat/model/mcpInteraction";

export const mcpInteractionApiEndpoints = {
  listPendingElicitations: "GET /api/v1/chats/{sessionCode}/elicitations",
  respondElicitation:
    "POST /api/v1/chats/{sessionCode}/elicitations/{elicitationId}/respond",
} as const;

export type McpElicitationAction = "accept" | "decline" | "cancel";

export interface McpElicitationResponseInput {
  action: McpElicitationAction;
  content?: Record<string, unknown>;
}

export interface McpElicitationResponseResult {
  elicitationId: string;
  action: McpElicitationAction;
  accepted: boolean;
}

/** Pending elicitations survive reconnects; the pending API restores the cards. */
export async function listPendingMcpElicitations(
  sessionCode: string,
  signal?: AbortSignal
): Promise<McpElicitationInteraction[]> {
  const data = await requestApi<{ elicitations?: unknown[] }>(
    mcpInteractionApiEndpoints.listPendingElicitations,
    { pathParams: { sessionCode }, signal }
  );
  const entries = Array.isArray(data?.elicitations) ? data.elicitations : [];
  return entries.flatMap((entry) => {
    const normalized = normalizeMcpElicitation(entry, { sessionCode });
    return normalized ? [normalized] : [];
  });
}

export function respondMcpElicitation(
  sessionCode: string,
  elicitationId: string,
  input: McpElicitationResponseInput
) {
  return requestApi<McpElicitationResponseResult>(
    mcpInteractionApiEndpoints.respondElicitation,
    {
      pathParams: { sessionCode, elicitationId },
      body: {
        action: input.action,
        ...(input.content ? { content: input.content } : {}),
      },
    }
  );
}
