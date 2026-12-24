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
  | { kind: "step_up"; request: McpStepUpAuthInteraction };

export const MCP_ELICITATION_EVENT_NAME = "tron.mcp.elicitation_requested";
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
    (rawUrl ? safeOrigin(rawUrl) : null);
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
  const isStepUp =
    name === MCP_STEP_UP_EVENT_NAME ||
    name.endsWith(".mcp.step_up_auth_required") ||
    type === "MCP_STEP_UP_AUTH_REQUIRED" ||
    type === "TRON.MCP.STEP_UP_AUTH_REQUIRED";
  if (!isElicitation && !isStepUp) return null;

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

/** Only https URLs are openable for URL-mode elicitations. */
export function safeMcpUrl(raw: string | null | undefined): URL | null {
  if (!raw) return null;
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== "https:" || parsed.username || parsed.password) {
      return null;
    }
    return parsed;
  } catch {
    return null;
  }
}

export function safeOrigin(raw: string | null | undefined): string | null {
  return safeMcpUrl(raw)?.origin ?? null;
}

export type McpElicitationFieldType = "string" | "number" | "integer" | "boolean" | "enum";

export interface McpElicitationField {
  name: string;
  title: string;
  description: string | null;
  type: McpElicitationFieldType;
  required: boolean;
  enumValues?: unknown[];
  defaultValue?: unknown;
  minLength?: number;
  maxLength?: number;
  minimum?: number;
  maximum?: number;
  pattern?: string;
  format?: string;
}

export interface McpElicitationFieldSpec {
  fields: McpElicitationField[];
  unsupported: string[];
}

/**
 * MCP elicitation only permits a flat object of string/number/integer/boolean
 * (optionally enum) fields. Unknown or nested shapes are reported, never
 * silently coerced into a submission.
 */
export function readMcpElicitationSchema(
  schema: Record<string, unknown> | null | undefined
): McpElicitationFieldSpec {
  const fields: McpElicitationField[] = [];
  const unsupported: string[] = [];
  const properties = asRecord(schema?.properties);
  if (!properties) return { fields, unsupported };
  const required = new Set(
    Array.isArray(schema?.required)
      ? schema.required.filter((key): key is string => typeof key === "string")
      : []
  );
  for (const [name, definition] of Object.entries(properties)) {
    const field = asRecord(definition);
    if (!field) {
      unsupported.push(name);
      continue;
    }
    const rawTypes = Array.isArray(field.type)
      ? field.type.filter((entry): entry is string => typeof entry === "string")
      : typeof field.type === "string"
      ? [field.type]
      : [];
    const types = rawTypes.filter((entry) => entry !== "null");
    const enumValues = Array.isArray(field.enum) ? field.enum : undefined;
    let type: McpElicitationFieldType | null = null;
    if (enumValues && enumValues.length > 0) {
      type = "enum";
    } else if (types.includes("string")) {
      type = "string";
    } else if (types.includes("integer")) {
      type = "integer";
    } else if (types.includes("number")) {
      type = "number";
    } else if (types.includes("boolean")) {
      type = "boolean";
    }
    if (!type) {
      unsupported.push(name);
      continue;
    }
    fields.push({
      name,
      title: typeof field.title === "string" && field.title.trim() ? field.title : name,
      description:
        typeof field.description === "string" && field.description.trim()
          ? field.description
          : null,
      type,
      required: required.has(name),
      enumValues,
      defaultValue: field.default,
      minLength: typeof field.minLength === "number" ? field.minLength : undefined,
      maxLength: typeof field.maxLength === "number" ? field.maxLength : undefined,
      minimum: typeof field.minimum === "number" ? field.minimum : undefined,
      maximum: typeof field.maximum === "number" ? field.maximum : undefined,
      pattern: typeof field.pattern === "string" ? field.pattern : undefined,
      format: typeof field.format === "string" ? field.format : undefined,
    });
  }
  return { fields, unsupported };
}

/** Initial form value from schema defaults; unknown fields stay untouched. */
export function createMcpElicitationInitialValue(
  spec: McpElicitationFieldSpec
): Record<string, unknown> {
  const value: Record<string, unknown> = {};
  for (const field of spec.fields) {
    if (field.defaultValue !== undefined) {
      value[field.name] = field.defaultValue;
    } else if (field.type === "boolean" && field.required) {
      value[field.name] = false;
    }
  }
  return value;
}

export type McpElicitationFieldError =
  | "required"
  | "number"
  | "integer"
  | "minLength"
  | "maxLength"
  | "minimum"
  | "maximum"
  | "pattern";

export function validateMcpElicitationValue(
  spec: McpElicitationFieldSpec,
  value: Record<string, unknown>
): Record<string, McpElicitationFieldError> {
  const errors: Record<string, McpElicitationFieldError> = {};
  for (const field of spec.fields) {
    const current = value[field.name];
    if (field.type === "boolean") {
      if (field.required && current === undefined) errors[field.name] = "required";
      continue;
    }
    if (current === undefined || current === null || current === "") {
      if (field.required) errors[field.name] = "required";
      continue;
    }
    if (field.type === "string" || field.type === "enum") {
      const text = String(current);
      if (field.minLength !== undefined && text.length < field.minLength) {
        errors[field.name] = "minLength";
      } else if (field.maxLength !== undefined && text.length > field.maxLength) {
        errors[field.name] = "maxLength";
      } else if (field.pattern) {
        try {
          if (!new RegExp(field.pattern).test(text)) errors[field.name] = "pattern";
        } catch {
          // An invalid server-side pattern cannot be enforced; the backend still validates.
        }
      }
      continue;
    }
    const numeric = typeof current === "number" ? current : Number(current);
    if (!Number.isFinite(numeric)) {
      errors[field.name] = "number";
    } else if (field.type === "integer" && !Number.isInteger(numeric)) {
      errors[field.name] = "integer";
    } else if (field.minimum !== undefined && numeric < field.minimum) {
      errors[field.name] = "minimum";
    } else if (field.maximum !== undefined && numeric > field.maximum) {
      errors[field.name] = "maximum";
    }
  }
  return errors;
}
