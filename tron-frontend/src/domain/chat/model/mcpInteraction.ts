import { safeMcpElicitationOrigin } from "@personai/agent-ui-chat-core";

/**
 * Chat-side MCP interaction payloads. Backend delivers these as AGUI CUSTOM
 * events (`tron.mcp.elicitation_requested` / `tron.mcp.step_up_auth_required`)
 * and exposes pending elicitations through the chat pending API.
 */

export type McpElicitationMode = "form" | "url";

export interface McpElicitationInteraction {
  id: string;
  sessionCode: string;
  runCode: string | null;
  providerId: string | null;
  accountKind: string | null;
  serverCode: string | null;
  serverName: string | null;
  toolName: string | null;
  message: string | null;
  mode: McpElicitationMode;
  requestedSchema: Record<string, unknown> | null;
  url: string | null;
  origin: string | null;
  expiresAt: number | null;
  createdAt: number;
}

export interface McpStepUpAuthInteraction {
  id: string;
  sessionCode: string;
  runCode: string | null;
  providerId: string;
  accountKind: string | null;
  serverCode: string | null;
  serverName: string | null;
  missingScopes: string[];
  resourceMetadata: string | null;
  message: string | null;
  createdAt: number;
}

export type McpInteractionEvent =
  | { kind: "elicitation"; request: McpElicitationInteraction }
  | {
      kind: "elicitation_resolved";
      elicitationId: string;
      sessionCode: string;
      runCode: string | null;
      reason: string | null;
    }
  | { kind: "step_up"; request: McpStepUpAuthInteraction };

export const MCP_ELICITATION_EVENT_NAME = "tron.mcp.elicitation_requested";
export const MCP_ELICITATION_RESOLVED_EVENT_NAME = "tron.mcp.elicitation_resolved";
export const MCP_STEP_UP_EVENT_NAME = "tron.mcp.step_up_auth_required";

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function firstString(record: Record<string, unknown>, keys: string[]): string | null {
  for (const key of keys) {
    const value = record[key];
    if (typeof value === "string" && value.trim().length > 0) {
      return value.trim();
    }
  }
  return null;
}

function toStringList(value: unknown): string[] {
  if (typeof value === "string") {
    return value
      .split(/[\s,]+/)
      .map((entry) => entry.trim())
      .filter((entry) => entry.length > 0);
  }
  if (!Array.isArray(value)) return [];
  return Array.from(
    new Set(
      value
        .filter((entry): entry is string => typeof entry === "string")
        .map((entry) => entry.trim())
        .filter((entry) => entry.length > 0),
    ),
  );
}

function toEpochMs(value: unknown): number | null {
  if (typeof value === "number" && Number.isFinite(value)) {
    return value > 0 && value < 1e11 ? value * 1000 : value;
  }
  if (typeof value === "string" && value.trim()) {
    const numeric = Number(value);
    if (Number.isFinite(numeric)) return toEpochMs(numeric);
    const parsed = Date.parse(value);
    return Number.isFinite(parsed) ? parsed : null;
  }
  return null;
}

export interface NormalizeElicitationContext {
  sessionCode?: string | null;
  runCode?: string | null;
  timestamp?: number | null;
}

/** Reads either a CUSTOM event payload or a pending-API record. */
export function normalizeMcpElicitation(
  raw: unknown,
  context: NormalizeElicitationContext = {}
): McpElicitationInteraction | null {
  const record = asRecord(raw);
  if (!record) return null;
  const sessionCode = firstString(record, ["sessionCode", "session_code"]) ?? context.sessionCode ?? "";
  const runCode = firstString(record, ["runCode", "run_code"]) ?? context.runCode ?? null;
  const serverCode = firstString(record, ["serverCode", "server_code"]);
  const toolName = firstString(record, ["toolName", "tool_name"]);
  const message = firstString(record, ["message", "prompt", "description"]);
  const rawUrl = firstString(record, ["url", "targetUrl", "target_url"]);
  const rawMode = firstString(record, ["mode"]);
  const mode: McpElicitationMode = rawMode?.toLowerCase() === "url" || (!rawMode && rawUrl)
    ? "url"
    : "form";
  const requestedSchema =
    asRecord(record.requestedSchema) ??
    asRecord(record.requested_schema) ??
    asRecord(record.schema) ??
    null;
  const origin =
    firstString(record, ["origin"]) ??
    (rawUrl ? safeMcpElicitationOrigin(rawUrl) : null);
  const explicitId = firstString(record, ["elicitationId", "elicitation_id", "id"]);
  const id =
    explicitId ??
    `elicitation:${runCode ?? ""}:${serverCode ?? ""}:${toolName ?? ""}:${message ?? ""}`;
  const createdAt =
    toEpochMs(record.createdAt ?? record.created_at) ??
    (typeof context.timestamp === "number" ? context.timestamp : null) ??
    Date.now();

  return {
    id,
    sessionCode,
    runCode,
    providerId: firstString(record, ["providerId", "provider_id"]),
    accountKind: firstString(record, ["accountKind", "account_kind"]),
    serverCode,
    serverName: firstString(record, ["serverName", "server_name"]),
    toolName,
    message,
    mode,
    requestedSchema,
    url: rawUrl,
    origin,
    expiresAt: toEpochMs(record.expiresAt ?? record.expires_at),
    createdAt,
  };
}

export function normalizeMcpStepUpAuth(
  raw: unknown,
  context: { sessionCode?: string | null; runCode?: string | null; timestamp?: number | null } = {}
): McpStepUpAuthInteraction | null {
  const record = asRecord(raw);
  if (!record) return null;
  const providerId = firstString(record, ["providerId", "provider_id"]) ?? "";
  const missingScopes = toStringList(
    record.missingScopes ?? record.missing_scopes ?? record.scopes
  );
  const sessionCode =
    firstString(record, ["sessionCode", "session_code"]) ?? context.sessionCode ?? "";
  const runCode = firstString(record, ["runCode", "run_code"]) ?? context.runCode ?? null;
  const explicitId = firstString(record, ["stepUpId", "step_up_id", "requestId", "request_id", "id"]);
  const id =
    explicitId ??
    `step-up:${runCode ?? ""}:${providerId}:${missingScopes.join(",")}`;
  const createdAt =
    toEpochMs(record.createdAt ?? record.created_at) ??
    (typeof context.timestamp === "number" ? context.timestamp : null) ??
    Date.now();

  return {
    id,
    sessionCode,
    runCode,
    providerId,
    accountKind: firstString(record, ["accountKind", "account_kind"]),
    serverCode: firstString(record, ["serverCode", "server_code"]),
    serverName: firstString(record, ["serverName", "server_name"]),
    missingScopes,
    resourceMetadata: firstString(record, [
      "resourceMetadata",
      "resource_metadata",
      "resourceMetadataUrl",
    ]),
    message: firstString(record, [
      "message",
      "description",
      "errorDescription",
      "error_description",
    ]),
    createdAt,
  };
}

/**
 * Parses an AGUI CUSTOM MCP event. Directly typed MCP events are accepted too
 * so a transport that flattens the CUSTOM envelope still reaches the cards.
 */
export function parseMcpInteractionEvent(
  event: unknown,
  fallbackSessionCode?: string | null
): McpInteractionEvent | null {
  const record = asRecord(event);
  if (!record) return null;
  const type = typeof record.type === "string" ? record.type.toUpperCase() : "";
  const name = typeof record.name === "string" ? record.name : "";
  const isElicitation =
    name === MCP_ELICITATION_EVENT_NAME ||
    name.endsWith(".mcp.elicitation_requested") ||
    type === "MCP_ELICITATION_REQUESTED" ||
    type === "TRON.MCP.ELICITATION_REQUESTED";
  const isElicitationResolved =
    name === MCP_ELICITATION_RESOLVED_EVENT_NAME ||
    name.endsWith(".mcp.elicitation_resolved") ||
    type === "MCP_ELICITATION_RESOLVED" ||
    type === "TRON.MCP.ELICITATION_RESOLVED";
  const isStepUp =
    name === MCP_STEP_UP_EVENT_NAME ||
    name.endsWith(".mcp.step_up_auth_required") ||
    type === "MCP_STEP_UP_AUTH_REQUIRED" ||
    type === "TRON.MCP.STEP_UP_AUTH_REQUIRED";
  if (!isElicitation && !isElicitationResolved && !isStepUp) return null;

  const payload =
    recordPayload(record.value) ??
    recordPayload(record.data) ??
    recordPayload(record.contextEventJson) ??
    recordPayload(record.context_event_json) ??
    record;
  const context = {
    sessionCode:
      (typeof record.threadId === "string" && record.threadId) ||
      (typeof record.sessionCode === "string" && record.sessionCode) ||
      fallbackSessionCode ||
      null,
    runCode: (typeof record.runId === "string" && record.runId) || null,
    timestamp: (() => {
      const raw = record.timestamp ?? record.occurredAt;
      if (typeof raw === "number" && Number.isFinite(raw)) return raw;
      if (typeof raw === "string") {
        const parsed = Date.parse(raw);
        return Number.isFinite(parsed) ? parsed : null;
      }
      return null;
    })(),
  };

  if (isElicitation) {
    const request = normalizeMcpElicitation(payload, context);
    return request ? { kind: "elicitation", request } : null;
  }
  if (isElicitationResolved) {
    const elicitationId = firstString(payload, ["elicitationId", "elicitation_id", "id"]);
    if (!elicitationId) return null;
    return {
      kind: "elicitation_resolved",
      elicitationId,
      sessionCode:
        firstString(payload, ["sessionCode", "session_code"]) ?? context.sessionCode ?? "",
      runCode: firstString(payload, ["runCode", "run_code"]) ?? context.runCode ?? null,
      reason: firstString(payload, ["reason"]),
    };
  }
  const request = normalizeMcpStepUpAuth(payload, context);
  return request ? { kind: "step_up", request } : null;
}

/** Some transports keep the CUSTOM payload as a JSON string. */
function recordPayload(value: unknown): Record<string, unknown> | null {
  const direct = asRecord(value);
  if (direct) return direct;
  if (typeof value !== "string" || !value.trim().startsWith("{")) return null;
  try {
    return asRecord(JSON.parse(value));
  } catch {
    return null;
  }
}
