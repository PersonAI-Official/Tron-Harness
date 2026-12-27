import { toastManager } from "@/components/ui/toast";
import { rememberCreatedChatSession } from "@/domain/chat/hooks/useChatSessionGroupList";
import type { ChatSession } from "@/domain/chat/model";
import { updateCapabilityPackPermissions } from "@/domain/settings/api/capabilityApi";
import { getCurrentLocale, i18n } from "@/i18n";
import { chatWorkspaceForSession } from "@/shared/api/chatWorkspaceScope";
import {
  ApiError,
  buildResolvedApiUrl,
  isApiError,
  unwrapApiEnvelope,
} from "@/shared/api/httpClient";

import { getCapabilityWorkspaceCode } from "./capabilityEnvironment";
import { createCapabilityChat } from "./chatBridge";
import {
  getCapabilitySurfacePack,
  refreshCapabilityCatalog,
  updateCapabilityPackGrants,
} from "./capabilityUiStore";
import { getCapabilityPageContextForPack, setCapabilityPageContext } from "./capabilityPageContext";
import { FloatingPanelFrame } from "./FloatingPanelFrame";
import { navigateCapability } from "./navigationBridge";
import {
  isConsentGatedPermission,
  requestCapabilityConfirm,
  requestCapabilityPermission,
} from "./permissionConsent";
import type {
  CapabilityApiInit,
  CapabilitySurfacePack,
  CapabilityUiContext,
  CapabilityUiToastTone,
} from "./types";

/* -------------------------------------------------------------------------- */
/* Typed errors                                                               */
/* -------------------------------------------------------------------------- */

export interface CapabilityApiErrorOptions {
  status?: number;
  code?: string;
  data?: unknown;
  permission?: string;
  cause?: unknown;
}

/** Error raised by the capability bridge for disallowed routes / HTTP failures. */
export class CapabilityApiError extends Error {
  code?: string;
  status?: number;
  data?: unknown;
  permission?: string;

  constructor(message: string, options: CapabilityApiErrorOptions = {}) {
    super(message, options.cause !== undefined ? { cause: options.cause } : undefined);
    this.name = "CapabilityApiError";
    this.code = options.code;
    this.status = options.status;
    this.data = options.data;
    if (options.permission !== undefined) this.permission = options.permission;
  }
}

/** The user denied a required `host.*` permission (or it was never declared). */
export class CapabilityPermissionDeniedError extends CapabilityApiError {
  declare permission: string;

  constructor(permission: string, message?: string) {
    super(message ?? i18n.t("capability:api.permissionDenied", { permission }), {
      code: "capability_permission_denied",
      permission,
    });
    this.name = "CapabilityPermissionDeniedError";
    this.permission = permission;
  }
}

/* -------------------------------------------------------------------------- */
/* Route whitelist + permission classification                                */
/* -------------------------------------------------------------------------- */

export interface CapabilityRoutePermission {
  /**
   * Permission required from `surfaces.json.permissions`. `null` marks an
   * endpoint whose handler enforces its own declaration/grant checks
   * (mirrors the backend `SelfEnforced` decision).
   */
  permission: string | null;
  /** True when the permission must also be granted (host.* consent flow). */
  host: boolean;
}

export type CapabilityRouteAccess = "read" | "write";

/**
 * A pure, declarative matcher over one `(method, normalized pathname)` pair.
 * All present fields must match; omit a field to leave that dimension open.
 */
export interface CapabilityRouteMatcher {
  /** First path segment after `/api/v1/` (e.g. `chats`, `admin`). */
  readonly area?: string | readonly string[];
  /** Exact normalized, decoded pathnames. */
  readonly exact?: readonly string[];
  /** Segment-bounded path prefixes (prefix must be followed by `/` or end). */
  readonly prefixes?: readonly string[];
  /** Substrings that must appear in the normalized, decoded pathname. */
  readonly contains?: readonly string[];
  /** Regular expression tested against the normalized, decoded pathname. */
  readonly pattern?: RegExp;
  /** Restrict to these uppercased HTTP methods. */
  readonly methods?: readonly string[];
  /** `read` matches GET/HEAD; `write` matches every other method. */
  readonly access?: CapabilityRouteAccess;
}

export type CapabilityRouteRule =
  | {
    readonly id: string;
    readonly match: CapabilityRouteMatcher;
    readonly decision: "deny";
  }
  | {
    readonly id: string;
    readonly match: CapabilityRouteMatcher;
    readonly decision: "allow";
    /** Required declaration; `null` = self-enforced by the endpoint handler. */
    readonly permission: string | null;
    /** True for consent-gated `host.*` permissions. */
    readonly host?: boolean;
  };

export type CapabilityRouteDecision =
  | { readonly kind: "deny" }
  | { readonly kind: "allow"; readonly permission: string | null; readonly host: boolean };

/**
 * Ordered route → permission table (OCP-H3). The first matching rule wins; no
 * match is a denial. Mirrors `application/capability/route_permissions.rs`
 * (`ROUTE_RULES`) in the backend: both layers must agree exactly so a plugin
 * is neither allowed by the bridge but rejected by the server, nor silently
 * widened beyond its declared permission.
 *
 * Adding a route is a one-row data change. `archive` is intentionally NOT a
 * chat deny fragment: the user decision is that `host.chat.run` may archive.
 * `/branch` IS a deny fragment (mirrors backend `ROUTE_RULES`): a pack must not
 * fork chat sessions.
 */
export const CAPABILITY_ROUTE_RULES: readonly CapabilityRouteRule[] = [
  /* ── Own-pack capability surface endpoints (backend `SelfEnforced`) ───── */
  {
    id: "capabilities.tools.list",
    match: {
      pattern: /^\/api\/v1\/capabilities\/packs\/[^/]+\/tools$/u,
      methods: ["GET"],
    },
    decision: "allow",
    permission: "tools.call",
  },
  {
    id: "capabilities.tools.invoke",
    match: {
      pattern: /^\/api\/v1\/capabilities\/packs\/[^/]+\/tools\/[^/]+\/invoke$/u,
      methods: ["POST"],
    },
    decision: "allow",
    permission: "tools.call",
  },
  {
    id: "capabilities.backend-call",
    match: {
      pattern: /^\/api\/v1\/capabilities\/packs\/[^/]+\/backend-call$/u,
      methods: ["POST"],
    },
    decision: "allow",
    permission: "backend.call",
  },
  {
    id: "capabilities.events",
    match: {
      pattern: /^\/api\/v1\/capabilities\/packs\/[^/]+\/events$/u,
      methods: ["GET"],
    },
    decision: "allow",
    // The events handler self-enforces: only an active, own-pack subscriber
    // can read it, so no declaration/grant check is layered on top.
    permission: null,
  },
  {
    // Everything else under /api/v1/capabilities/* is host management
    // (surfaces, assets, permissions, queue, center, extensions, config...).
    id: "capabilities.denied",
    match: { area: "capabilities" },
    decision: "deny",
  },
  /* ── Chats: broad host.chat.run minus privileged/destructive routes ───── */
  {
    id: "chats.delete",
    match: { area: "chats", methods: ["DELETE"] },
    decision: "deny",
  },
  {
    id: "chats.privileged",
    match: {
      area: "chats",
      contains: [
        "/sudo-inputs",
        "/plan/approve",
        "/elicitations",
        "/user-input-requests",
        "/answers",
        "/branch",
      ],
    },
    decision: "deny",
  },
  {
    id: "chats.run",
    match: { area: "chats" },
    decision: "allow",
    permission: "host.chat.run",
    host: true,
  },
  /* ── Tasks & task flows ────────────────────────────────────────────────── */
  {
    id: "tasks.read",
    match: { area: "tasks", access: "read" },
    decision: "allow",
    permission: "host.tasks.read",
    host: true,
  },
  {
    id: "tasks.write",
    match: { area: "tasks" },
    decision: "allow",
    permission: "host.tasks.write",
    host: true,
  },
  {
    id: "task-flows.read",
    match: { area: "task-flows", access: "read" },
    decision: "allow",
    permission: "host.tasks.read",
    host: true,
  },
  {
    id: "task-flows.write",
    match: { area: "task-flows" },
    decision: "deny",
  },
  /* ── Projects ──────────────────────────────────────────────────────────── */
  {
    id: "projects.read",
    match: { area: "projects", access: "read" },
    decision: "allow",
    permission: "host.projects.read",
    host: true,
  },
  {
    id: "projects.read-only-post",
    match: {
      area: "projects",
      methods: ["POST"],
      exact: ["/api/v1/projects/list", "/api/v1/projects/get"],
    },
    decision: "allow",
    permission: "host.projects.read",
    host: true,
  },
  {
    id: "projects.write",
    match: { area: "projects" },
    decision: "allow",
    permission: "host.projects.write",
    host: true,
  },
  /* ── Directories ───────────────────────────────────────────────────────── */
  {
    id: "directories.read",
    match: { area: "directories", access: "read" },
    decision: "allow",
    permission: "host.directories.read",
    host: true,
  },
  {
    id: "directories.write",
    match: { area: "directories" },
    decision: "allow",
    permission: "host.directories.write",
    host: true,
  },
  /* ── Resources ─────────────────────────────────────────────────────────── */
  {
    id: "resources.read",
    match: { area: "resources", access: "read" },
    decision: "allow",
    permission: "host.resources.read",
    host: true,
  },
  {
    id: "resources.read-only-post",
    match: {
      area: "resources",
      methods: ["POST"],
      exact: [
        "/api/v1/resources/page",
        "/api/v1/resources/get",
        "/api/v1/resources/download-binary",
      ],
    },
    decision: "allow",
    permission: "host.resources.read",
    host: true,
  },
  {
    id: "resources.write",
    match: { area: "resources" },
    decision: "allow",
    permission: "host.resources.write",
    host: true,
  },
  /* ── Workspaces (legacy top-level + /admin/workspaces) ─────────────────── */
  {
    id: "workspaces.read",
    match: { area: "workspaces", access: "read" },
    decision: "allow",
    permission: "host.workspaces.read",
    host: true,
  },
  {
    id: "workspaces.write",
    match: { area: "workspaces" },
    decision: "allow",
    permission: "host.workspaces.write",
    host: true,
  },
  {
    id: "admin.workspaces.read",
    match: {
      area: "admin",
      prefixes: ["/api/v1/admin/workspaces"],
      access: "read",
    },
    decision: "allow",
    permission: "host.workspaces.read",
    host: true,
  },
  {
    id: "admin.workspaces.write",
    match: { area: "admin", prefixes: ["/api/v1/admin/workspaces"] },
    decision: "allow",
    permission: "host.workspaces.write",
    host: true,
  },
  {
    id: "admin.denied",
    match: { area: "admin" },
    decision: "deny",
  },
  /* ── Agents (execution streams are host.chat.run) ──────────────────────── */
  {
    id: "agents.run",
    match: { prefixes: ["/api/v1/agents/runs", "/api/v1/agents/agui"] },
    decision: "allow",
    permission: "host.chat.run",
    host: true,
  },
  {
    id: "agents.read",
    match: { area: "agents", access: "read" },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "agents.write",
    match: { area: "agents" },
    decision: "allow",
    permission: "host.agents.write",
    host: true,
  },
  /* ── Skills ────────────────────────────────────────────────────────────── */
  {
    id: "skills.read",
    match: { area: "skills", access: "read" },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "skills.search",
    match: {
      area: "skills",
      methods: ["POST"],
      exact: ["/api/v1/skills/search"],
    },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "skills.write",
    match: { area: "skills" },
    decision: "allow",
    permission: "host.skills.write",
    host: true,
  },
  /* ── Models / providers ────────────────────────────────────────────────── */
  {
    id: "models.read",
    match: { area: ["models", "model-providers"], access: "read" },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "models.write",
    match: { area: ["models", "model-providers"] },
    decision: "allow",
    permission: "host.models.write",
    host: true,
  },
  /* ── Prompts ───────────────────────────────────────────────────────────── */
  {
    id: "prompts.read",
    match: { area: "prompts", access: "read" },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "prompts.write",
    match: { area: "prompts" },
    decision: "allow",
    permission: "host.prompts.write",
    host: true,
  },
  /* ── MCP ───────────────────────────────────────────────────────────────── */
  {
    id: "mcp.read",
    match: { area: "mcp", access: "read" },
    decision: "allow",
    permission: "agent.read",
  },
  {
    id: "mcp.write",
    match: { area: "mcp" },
    decision: "allow",
    permission: "host.mcp.write",
    host: true,
  },
  /* ── Host-only families: explicit denies mirror backend rows ──────────── */
  {
    id: "remote.denied",
    match: { area: "remote" },
    decision: "deny",
  },
  {
    id: "profiles.denied",
    match: { area: "profiles" },
    decision: "deny",
  },
  {
    id: "observability.denied",
    match: { area: "observability" },
    decision: "deny",
  },
];

function isReadMethod(method: string): boolean {
  return method === "GET" || method === "HEAD";
}

/**
 * C0 + DEL + C1 control chars: matches Rust's `char::is_control` used by the
 * backend normalizer so both sides reject the same malformed paths.
 */
function hasControlChars(value: string): boolean {
  return /[\u0000-\u001f\u007f-\u009f]/u.test(value);
}

function hasDotSegment(pathname: string): boolean {
  return pathname.split("/").some((segment) => segment === "." || segment === "..");
}

function stripTrailingSlashes(pathname: string): string {
  return pathname.replace(/\/+$/u, "") || "/";
}

interface ParsedCapabilityPath {
  pathname: string;
  search: string;
}

/**
 * Strict normalization of a plugin supplied API path (R2-P1-1):
 * - only same-origin absolute `/api/v1/...` paths;
 * - reject raw `%2f`/`%5c`, backslashes, control chars, `//`, and
 *   `.`/`..` segments both before and after percent-decoding;
 * - query/hash are stripped from the pathname (the query is kept separately);
 * - trailing `/` is trimmed.
 * A rejected path is denied by the bridge before any route classification.
 */
function parseCapabilityApiPath(path: string): ParsedCapabilityPath | null {
  if (typeof path !== "string") return null;
  if (!path.startsWith("/api/v1/")) return null;

  // Validate the raw path before the URL parser: WHATWG URL silently resolves
  // `.`/`..` segments and special-cases `//`, which could mask traversal.
  const rawPath = path.split(/[?#]/, 1)[0] ?? "";
  if (!rawPath.startsWith("/api/v1/")) return null;
  if (/%(?:2f|5c)/i.test(rawPath)) return null;
  if (rawPath.includes("\\") || hasControlChars(rawPath)) return null;
  if (rawPath.includes("//") || hasDotSegment(rawPath)) return null;

  let decoded: string;
  try {
    decoded = decodeURIComponent(rawPath);
  } catch {
    return null;
  }
  if (decoded.includes("\\") || hasControlChars(decoded)) return null;
  if (decoded.includes("//") || hasDotSegment(decoded)) return null;
  const normalizedDecoded = stripTrailingSlashes(decoded);
  if (!normalizedDecoded.startsWith("/api/v1/")) return null;

  const origin = typeof window !== "undefined" ? window.location.origin : "http://localhost";
  let url: URL;
  try {
    url = new URL(path, origin);
  } catch {
    return null;
  }
  if (typeof window !== "undefined" && url.origin !== window.location.origin) return null;
  if (url.pathname.includes("//") || hasDotSegment(url.pathname)) return null;

  const pathname = stripTrailingSlashes(rawPath);
  if (!pathname.startsWith("/api/v1/")) return null;
  return { pathname, search: url.search };
}

/** Returns the normalized pathname for a plugin supplied API path, or null. */
export function normalizeCapabilityApiPath(path: string): string | null {
  return parseCapabilityApiPath(path)?.pathname ?? null;
}

function decodeCapabilityPathname(pathname: string): string {
  try {
    return decodeURIComponent(pathname);
  } catch {
    return pathname;
  }
}

function capabilityRouteRuleMatches(
  match: CapabilityRouteMatcher,
  method: string,
  pathname: string,
  segments: readonly string[],
): boolean {
  if (match.area !== undefined) {
    const area = segments[2] ?? "";
    const areas = typeof match.area === "string" ? [match.area] : match.area;
    if (!areas.includes(area)) return false;
  }
  if (match.methods !== undefined && !match.methods.includes(method)) return false;
  if (match.access === "read" && !isReadMethod(method)) return false;
  if (match.access === "write" && isReadMethod(method)) return false;
  if (match.exact !== undefined && !match.exact.includes(pathname)) return false;
  if (
    match.prefixes !== undefined
    && !match.prefixes.some((prefix) => pathname === prefix || pathname.startsWith(`${prefix}/`))
  ) {
    return false;
  }
  if (match.contains !== undefined && !match.contains.some((fragment) => pathname.includes(fragment))) {
    return false;
  }
  if (match.pattern !== undefined && !match.pattern.test(pathname)) return false;
  return true;
}

/**
 * Generic evaluator for {@link CAPABILITY_ROUTE_RULES}: first matching rule
 * wins, no match is denied. `path` is a plugin supplied path (validated and
 * normalized here), so callers cannot bypass strict path normalization.
 */
export function evaluateCapabilityRoute(method: string, path: string): CapabilityRouteDecision {
  const normalized = normalizeCapabilityApiPath(path);
  if (!normalized) return { kind: "deny" };
  const pathname = decodeCapabilityPathname(normalized);
  const verb = (method || "GET").toUpperCase();
  const segments = pathname.split("/").filter(Boolean);
  if (segments[0] !== "api" || segments[1] !== "v1") return { kind: "deny" };
  for (const rule of CAPABILITY_ROUTE_RULES) {
    if (!capabilityRouteRuleMatches(rule.match, verb, pathname, segments)) continue;
    if (rule.decision === "deny") return { kind: "deny" };
    return { kind: "allow", permission: rule.permission, host: rule.host === true };
  }
  return { kind: "deny" };
}

/**
 * Route → permission map for `ctx.api.request` / `ctx.api.stream`.
 * Returns `null` when the route is denied (or the path is malformed).
 */
export function capabilityRoutePermission(
  method: string,
  path: string,
): CapabilityRoutePermission | null {
  const decision = evaluateCapabilityRoute(method, path);
  if (decision.kind === "deny") return null;
  return { permission: decision.permission, host: decision.host };
}

interface CapabilityPackPath {
  packId: string;
  rest: string;
}

function parseCapabilityPackPath(pathname: string): CapabilityPackPath | null {
  const match = /^\/api\/v1\/capabilities\/packs\/([^/]+)(\/.*)?$/.exec(pathname);
  if (!match) return null;
  try {
    return { packId: decodeURIComponent(match[1]), rest: match[2] ?? "" };
  } catch {
    return null;
  }
}

type PackResolver = () => CapabilitySurfacePack | undefined;

function resolvePack(packId: string, getPack?: PackResolver): CapabilitySurfacePack | undefined {
  // The catalogue store is authoritative: consent grants update it in place,
  // so reading it first makes the just-granted permission visible immediately.
  return getCapabilitySurfacePack(packId) ?? getPack?.();
}

type PermissionDecision = "granted" | "needs-consent" | "not-declared";

function decidePermission(pack: CapabilitySurfacePack, permission: string): PermissionDecision {
  if (!pack.permissions.includes(permission)) return "not-declared";
  if (!isConsentGatedPermission(permission)) return "granted";
  return pack.grants.includes(permission) ? "granted" : "needs-consent";
}

function routeNotAllowed(): CapabilityApiError {
  return new CapabilityApiError(i18n.t("capability:api.routeNotAllowed"), {
    code: "capability_route_not_allowed",
  });
}

/* -------------------------------------------------------------------------- */
/* Permission grants (PUT /permissions)                                       */
/* -------------------------------------------------------------------------- */

/** Persist a `host.*` grant server-side and refresh the cached catalogue. */
const inFlightGrants = new Map<string, Promise<void>>();

export async function grantCapabilityPermission(packId: string, permission: string): Promise<void> {
  // A concurrent request may have just persisted the same grant.
  if (getCapabilitySurfacePack(packId)?.grants.includes(permission)) return;
  const key = `${packId}\u0000${permission}`;
  const inFlight = inFlightGrants.get(key);
  if (inFlight) return inFlight;

  const run = (async () => {
    // Host UI operation: delegate to the settings API helper, which is the
    // single owner of the `X-Tron-Host-Operation` header, endpoint and payload
    // shape for permission mutations (R2-P0-3). The capability bridge never
    // hand-writes that host-only header itself.
    const result = await updateCapabilityPackPermissions(packId, { [permission]: true }).catch((error: unknown) => {
      throw new CapabilityApiError(i18n.t("capability:permission.failed"), {
        code: "capability_permission_save_failed",
        status: isApiError(error) ? error.status : undefined,
        cause: error,
      });
    });
    const current = getCapabilitySurfacePack(packId);
    const fromResponse = Array.isArray(result?.grants)
      ? result.grants.filter((item) => item && item.granted).map((item) => item.permission)
      : null;
    const fallback = Array.from(new Set([...(current?.grants ?? []), permission]));
    updateCapabilityPackGrants(packId, fromResponse ?? fallback);
  })();

  inFlightGrants.set(key, run);
  try {
    await run;
  } finally {
    if (inFlightGrants.get(key) === run) inFlightGrants.delete(key);
  }
}

async function authorizeCapabilityRequest(
  packId: string,
  getPack: PackResolver | undefined,
  method: string,
  pathname: string,
): Promise<CapabilityRoutePermission> {
  const route = capabilityRoutePermission(method, pathname);
  if (!route) throw routeNotAllowed();

  const packRoute = parseCapabilityPackPath(pathname);
  if (packRoute && packRoute.packId !== packId) {
    throw new CapabilityApiError(i18n.t("capability:api.foreignPack"), {
      code: "capability_foreign_pack",
    });
  }

  const pack = resolvePack(packId, getPack);
  if (!pack) {
    throw new CapabilityApiError(i18n.t("capability:api.packUnavailable"), {
      code: "capability_pack_unavailable",
    });
  }

  // Self-enforced endpoints (`permission: null`, e.g. own-pack events) check
  // their own declaration/grant contract in the handler; own-pack was already
  // verified above.
  const permission = route.permission;
  if (permission === null) return route;

  const decision = decidePermission(pack, permission);
  if (decision === "not-declared") {
    throw new CapabilityPermissionDeniedError(
      permission,
      i18n.t("capability:api.permissionNotDeclared", { permission }),
    );
  }
  if (decision === "needs-consent") {
    const allowed = await requestCapabilityPermission({
      packId,
      packName: pack.name,
      permission,
    });
    if (!allowed) {
      throw new CapabilityPermissionDeniedError(
        permission,
        i18n.t("capability:api.permissionDenied", { permission }),
      );
    }
    // Persist the grant, update the cached catalogue, then retry the request
    // exactly once (the original call continues below after this resolves).
    // Coalesced waiters skip the PUT if a sibling already persisted it.
    const latest = resolvePack(packId, getPack);
    if (!latest?.grants.includes(permission)) {
      await grantCapabilityPermission(packId, permission);
    }
  }
  return route;
}

/* -------------------------------------------------------------------------- */
/* Fetch plumbing                                                             */
/* -------------------------------------------------------------------------- */

function isBodyInitValue(value: unknown): value is BodyInit {
  if (typeof value === "string") return true;
  if (typeof Blob !== "undefined" && value instanceof Blob) return true;
  if (typeof FormData !== "undefined" && value instanceof FormData) return true;
  if (typeof URLSearchParams !== "undefined" && value instanceof URLSearchParams) return true;
  if (value instanceof ArrayBuffer) return true;
  if (ArrayBuffer.isView(value)) return true;
  if (typeof ReadableStream !== "undefined" && value instanceof ReadableStream) return true;
  return false;
}

function serializeCapabilityBody(body: unknown): { body: BodyInit | undefined; json: boolean } {
  if (body === undefined) return { body: undefined, json: false };
  if (isBodyInitValue(body)) return { body, json: false };
  return { body: JSON.stringify(body), json: true };
}

function buildCapabilityFetchUrl(
  pathname: string,
  search: string,
  init: CapabilityApiInit | undefined,
  body?: unknown,
): string {
  const query: Record<string, string> = {};
  if (search) {
    new URLSearchParams(search).forEach((value, key) => {
      query[key] = value;
    });
  }
  // Mirror httpClient.requestUrl: an explicit body.workspaceCode (or the
  // workspace remembered for body.sessionCode) becomes the workspaceCode query
  // parameter, while an explicit init.query still wins. Without this a
  // create-session call for a non-active workspace carried the active
  // workspace in the URL while the body named another one.
  if (
    isWorkspaceChatPath(pathname)
    && body !== null
    && typeof body === "object"
    && !Array.isArray(body)
    && !isBodyInitValue(body)
  ) {
    const record = body as Record<string, unknown>;
    if (typeof record.workspaceCode === "string" && record.workspaceCode) {
      query.workspaceCode = record.workspaceCode;
    } else if (typeof record.sessionCode === "string" && record.sessionCode) {
      const remembered = chatWorkspaceForSession(record.sessionCode);
      if (remembered) query.workspaceCode = remembered;
    }
  }
  if (init?.query) {
    for (const [key, value] of Object.entries(init.query)) {
      if (value === undefined || value === null || value === "") continue;
      query[key] = String(value);
    }
  }
  // Direct capability tool calls resolve workspace-scoped variables and
  // external-account credentials on the server. The workspace always comes
  // from the host store (never a plugin-supplied query value): the plugin
  // cannot widen its scope by naming a different workspace. The server still
  // validates that the workspace is active.
  if (isCapabilitySurfaceToolPath(pathname)) {
    delete query.workspaceCode;
    const workspace = getCapabilityWorkspaceCode();
    if (workspace) query.workspaceCode = workspace;
  }
  // Build from the exact normalized pathname that was just validated and
  // authorized. Never use buildApiUrl here: its `{param}` template expansion
  // would rewrite a literal like `.{x}.` into `..` (or `sessions{x}` into
  // `sessions`) AFTER route classification, changing the request target (or
  // dodging PACK_PAGE forcing). buildResolvedApiUrl shares the same query and
  // chat workspaceCode fallback semantics without touching the path.
  return buildResolvedApiUrl(pathname, query);
}

/** Same workspace-scoped chat paths as `httpClient.requestUrl`. */
function isWorkspaceChatPath(path: string): boolean {
  return path.startsWith("/api/v1/chats/")
    || path.startsWith("/api/v1/agents/agui/streams/")
    || path.startsWith("/api/v1/agents/runs");
}

/** This pack's direct tool list/invoke endpoints. */
function isCapabilitySurfaceToolPath(path: string): boolean {
  return /^\/api\/v1\/capabilities\/packs\/[^/]+\/tools(?:\/.*)?$/.test(path);
}

const CAPABILITY_PACK_HEADER = "X-Tron-Capability-Pack";

function buildCapabilityHeaders(
  packId: string,
  init: CapabilityApiInit | undefined,
  json: boolean,
): Headers {
  const headers = new Headers(init?.headers);
  // R2-P0-3: never let a plugin smuggle host-only / identity headers onto a
  // capability-originated request. Strip X-Assistant-Code, X-Tron-Host-
  // Operation and every other X-Tron-* header (case-insensitive), then let the
  // bridge set its own pack identity below.
  for (const name of Array.from(headers.keys())) {
    const lower = name.toLowerCase();
    if (lower === "x-assistant-code" || lower.startsWith("x-tron-")) {
      headers.delete(name);
    }
  }
  headers.set("Accept-Language", getCurrentLocale());
  if (json && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  // Shared security contract: every capability-originated request (native
  // slots and iframe RPC both flow through here) identifies its owning pack so
  // the backend guard can enforce declared + granted permissions server-side.
  // Set last so a plugin cannot spoof or drop the header.
  headers.set(CAPABILITY_PACK_HEADER, packId);
  return headers;
}

function isAbortError(error: unknown): boolean {
  return error instanceof DOMException
    ? error.name === "AbortError"
    : (error as { name?: unknown } | null)?.name === "AbortError";
}

function apiErrorFromResponse(
  response: Response,
  payload: unknown,
  method: string,
): CapabilityApiError {
  const record = payload && typeof payload === "object"
    ? payload as Record<string, unknown>
    : null;
  let pathname = "";
  try {
    pathname = new URL(response.url || "/", window.location.origin).pathname;
  } catch {
    pathname = "";
  }
  const headerMessage = response.headers.get("X-Tron-Error-Message");
  const message = record && typeof record.message === "string" && record.message
    ? record.message
    : headerMessage || `${method} ${pathname} failed with ${response.status}`;
  return new CapabilityApiError(message, {
    status: response.status,
    code: record && typeof record.code === "string" ? record.code : undefined,
    data: record && "data" in record ? record.data : undefined,
  });
}

function unwrapCapabilityEnvelope<T>(payload: unknown): T {
  try {
    return unwrapApiEnvelope<T>(payload);
  } catch (error) {
    if (isApiError(error)) {
      throw new CapabilityApiError(error.message, {
        status: error.status,
        code: error.code,
        data: error.data,
        cause: error,
      });
    }
    throw error;
  }
}

/* -------------------------------------------------------------------------- */
/* Capability PACK_PAGE session creation (P0-3)                               */
/* -------------------------------------------------------------------------- */

const CHAT_SESSION_CREATE_PATH = "/api/v1/chats/sessions";
const CHAT_SESSION_CREATED_EVENT = "tron:chat-session-created";
const CHAT_SESSION_UPDATED_EVENT = "tron:chat-session-updated";

function isJsonObjectBody(body: unknown): body is Record<string, unknown> {
  return body !== null
    && typeof body === "object"
    && !Array.isArray(body)
    && !isBodyInitValue(body);
}

/** Parse a JSON object body, accepting either an object or its JSON string. */
function readCapabilityJsonObjectBody(body: unknown): Record<string, unknown> | null {
  if (typeof body === "string") {
    try {
      const parsed: unknown = JSON.parse(body);
      return isJsonObjectBody(parsed) ? parsed : null;
    } catch {
      return null;
    }
  }
  return isJsonObjectBody(body) ? body : null;
}

function declaredCapabilitySurfaceId(
  pack: CapabilitySurfacePack | undefined,
  candidate: unknown,
): string | null {
  if (!pack || typeof candidate !== "string" || !candidate) return null;
  return pack.surfaces.some((surface) => surface && surface.id === candidate)
    ? candidate
    : null;
}

function routeCapabilitySurfaceId(pack: CapabilitySurfacePack): string | null {
  if (typeof window === "undefined") return null;
  const match = /^\/capability-pages\/([^/]+)\/([^/]+)\/?$/u.exec(window.location.pathname);
  if (!match) return null;
  try {
    if (decodeURIComponent(match[1]) !== pack.packId) return null;
    return declaredCapabilitySurfaceId(pack, decodeURIComponent(match[2]));
  } catch {
    return null;
  }
}

/**
 * Resolve the surface id for a bridge-created PACK_PAGE session and force the
 * source fields. A plugin may only ever create a session owned by its own pack
 * and a surface that pack actually declares — supplied sourceType/sourceCode
 * and pageContext.packId are overwritten unconditionally.
 *
 * Surface resolution order: the plugin's `pageContext.surfaceId` (when declared
 * by the calling pack), the merged capability page context for this pack, then
 * the current `/capability-pages/{pack}/{surface}` route. No valid surface
 * throws instead of falling back to a MANUAL session.
 */
function resolveCapabilitySessionCreate(
  packId: string,
  getPack: PackResolver | undefined,
  rawBody: unknown,
): { body: Record<string, unknown>; workspaceCode: string | null } {
  const pack = resolvePack(packId, getPack);
  if (!pack) {
    throw new CapabilityApiError(i18n.t("capability:api.packUnavailable"), {
      code: "capability_pack_unavailable",
    });
  }

  const parsedBody = readCapabilityJsonObjectBody(rawBody);
  if (!parsedBody) {
    throw new CapabilityApiError(i18n.t("capability:api.sessionBodyInvalid"), {
      code: "capability_session_body_invalid",
    });
  }

  const rawPageContext = parsedBody.pageContext;
  const pageContext = rawPageContext !== null
    && typeof rawPageContext === "object"
    && !Array.isArray(rawPageContext)
    ? rawPageContext as Record<string, unknown>
    : {};

  let surfaceId = declaredCapabilitySurfaceId(pack, pageContext.surfaceId);
  if (!surfaceId) {
    // Prefer this pack's own published context (not a cross-pack merged
    // snapshot), so non-`page` surfaces (widgets, tabs, composer actions) can
    // resolve their surfaceId without relying on the current route.
    const active = getCapabilityPageContextForPack(packId);
    if (active) surfaceId = declaredCapabilitySurfaceId(pack, active.surfaceId);
  }
  if (!surfaceId) surfaceId = routeCapabilitySurfaceId(pack);
  if (!surfaceId) {
    throw new CapabilityApiError(i18n.t("capability:api.sessionSurfaceRequired"), {
      code: "capability_session_surface_required",
    });
  }

  const workspaceCode = typeof parsedBody.workspaceCode === "string" && parsedBody.workspaceCode
    ? parsedBody.workspaceCode
    : null;

  return {
    workspaceCode,
    body: {
      ...parsedBody,
      sourceType: "PACK_PAGE",
      sourceCode: `${packId}/${surfaceId}`,
      pageContext: { ...pageContext, packId, surfaceId },
    },
  };
}

/**
 * Notify the host after a bridge-created PACK_PAGE session: the sidebar
 * (`tron:chat-session-created`) adds the returned session optimistically, and
 * the chat page bumps its session-group refresh key on
 * `tron:chat-session-updated`. Mirrors what the host `createChatSession` +
 * `revealSession` flow does.
 */
function notifyCapabilitySessionCreated(result: unknown, workspaceCode: string | null): void {
  if (typeof window === "undefined") return;
  const record = result !== null && typeof result === "object" && !Array.isArray(result)
    ? { ...(result as Record<string, unknown>) }
    : null;
  const sessionCode = record
    ? (typeof record.sessionCode === "string" && record.sessionCode
      ? record.sessionCode
      : typeof record.session_code === "string" && record.session_code
        ? record.session_code
        : null)
    : null;

  if (!record || !sessionCode) {
    // Unknown payload shape: fall back to a generic refresh signal.
    window.dispatchEvent(new Event(CHAT_SESSION_CREATED_EVENT));
    window.dispatchEvent(new Event(CHAT_SESSION_UPDATED_EVENT));
    return;
  }

  if (record.sessionCode !== sessionCode) record.sessionCode = sessionCode;
  if (!record.workspaceCode && workspaceCode) record.workspaceCode = workspaceCode;

  // Mirror the host createChatSession flow: remember the session's workspace
  // so chat URLs / remembered-session lookups resolve before the list refetch.
  try {
    rememberCreatedChatSession(record as unknown as ChatSession);
  } catch (error) {
    console.warn("[capability-ui] failed to remember created session", error);
  }
  window.dispatchEvent(new CustomEvent(CHAT_SESSION_CREATED_EVENT, { detail: record }));
  window.dispatchEvent(new CustomEvent(CHAT_SESSION_UPDATED_EVENT, { detail: { session: record } }));
}

/* -------------------------------------------------------------------------- */
/* Shared request/response pipeline (OCP-H3)                                  */
/* -------------------------------------------------------------------------- */

/**
 * Everything `request` and `stream` need after path validation, authorization
 * (including host.* consent), PACK_PAGE session forcing, body serialization,
 * header sanitization and URL building. Produced once by
 * {@link prepareCapabilityRequest}; both API modes send it the same way.
 */
interface PreparedCapabilityRequest {
  method: string;
  pathname: string;
  route: CapabilityRoutePermission;
  body: BodyInit | undefined;
  headers: Headers;
  url: string;
  cache: RequestCache | undefined;
  signal: AbortSignal | undefined;
  keepalive: boolean | undefined;
  isSessionCreate: boolean;
  sessionWorkspaceCode: string | null;
}

/**
 * Shared request pipeline: strict path normalization, route classification,
 * authorization/consent, PACK_PAGE session forcing (for both `request` and
 * `stream`), body serialization, reserved-header sanitization and URL building.
 */
async function prepareCapabilityRequest(
  packId: string,
  getPack: PackResolver | undefined,
  path: string,
  init: CapabilityApiInit | undefined,
  mode: "request" | "stream",
): Promise<PreparedCapabilityRequest> {
  const parsed = parseCapabilityApiPath(path);
  if (!parsed) throw routeNotAllowed();
  const method = (init?.method ?? "GET").toUpperCase();
  const route = await authorizeCapabilityRequest(packId, getPack, method, parsed.pathname);

  // P0-3: every bridge POST to /api/v1/chats/sessions becomes a PACK_PAGE
  // session owned by the calling pack — never a MANUAL session and never a
  // different pack's sourceCode. Request and stream share this interception.
  const isSessionCreate = method === "POST"
    && decodeCapabilityPathname(parsed.pathname).replace(/\/+$/u, "") === CHAT_SESSION_CREATE_PATH;
  let requestBody: unknown = init?.body;
  let sessionWorkspaceCode: string | null = null;
  if (isSessionCreate) {
    const session = resolveCapabilitySessionCreate(packId, getPack, init?.body);
    requestBody = session.body;
    sessionWorkspaceCode = session.workspaceCode;
  }

  const { body, json } = serializeCapabilityBody(requestBody);
  return {
    method,
    pathname: parsed.pathname,
    route,
    body,
    headers: buildCapabilityHeaders(packId, init, json),
    url: buildCapabilityFetchUrl(parsed.pathname, parsed.search, init, requestBody),
    cache: init?.cache ?? (mode === "stream" ? "no-store" : undefined),
    signal: init?.signal,
    keepalive: init?.keepalive,
    isSessionCreate,
    sessionWorkspaceCode,
  };
}

async function sendCapabilityRequest(prepared: PreparedCapabilityRequest): Promise<Response> {
  try {
    return await fetch(prepared.url, {
      method: prepared.method,
      headers: prepared.headers,
      body: prepared.body,
      credentials: "include",
      cache: prepared.cache,
      signal: prepared.signal,
      keepalive: prepared.keepalive,
    });
  } catch (error) {
    if (isAbortError(error)) throw error;
    throw new CapabilityApiError(i18n.t("capability:api.requestFailed", { status: 0 }), {
      code: "capability_request_failed",
      cause: error,
    });
  }
}

interface CapabilityExchangeResult {
  prepared: PreparedCapabilityRequest;
  response: Response;
}

interface CapabilityResponseContext {
  packId: string;
  getPack: PackResolver | undefined;
  prepared: PreparedCapabilityRequest;
  /** True when this response is already the single replay after re-consent. */
  retried: boolean;
  /** Re-authorize (consent dialog) + replay the request at most once. */
  retry: () => Promise<CapabilityExchangeResult>;
}

function isCapabilityPermissionRequiredResponse(response: Response, payload: unknown): boolean {
  if (response.status !== 403 || !payload || typeof payload !== "object") return false;
  return (payload as { code?: unknown }).code === "CAPABILITY_PERMISSION_REQUIRED";
}

/**
 * Shared response pipeline (R2-P1-2, OCP-H3) used by both `request` and
 * `stream`. A `403 CAPABILITY_PERMISSION_REQUIRED` for a consent-gated `host.*`
 * permission means the local grant cache is stale (e.g. revoked in another
 * tab): drop the cached grant, refresh the catalogue, and — on the first such
 * response — re-run authorization so the user is prompted once and the request
 * is replayed. If the retry still fails, or consent is declined,
 * `CapabilityPermissionDeniedError` is thrown with the permission. There is no
 * path that leaves the caller stuck on a cached 403 forever.
 */
async function handleCapabilityResponse(
  response: Response,
  context: CapabilityResponseContext,
): Promise<CapabilityExchangeResult> {
  if (response.ok) return { prepared: context.prepared, response };

  const payload = await response.json().catch(() => null);
  if (!isCapabilityPermissionRequiredResponse(response, payload)) {
    throw apiErrorFromResponse(response, payload, context.prepared.method);
  }

  const permission = context.prepared.route.permission;
  if (permission === null || !isConsentGatedPermission(permission)) {
    // Non-consent permission (agent.read / tools.call / backend.call): the
    // cached declaration may be stale, so refresh, then surface the server's
    // structured error unchanged.
    refreshCapabilityCatalog();
    throw apiErrorFromResponse(response, payload, context.prepared.method);
  }

  const pack = resolvePack(context.packId, context.getPack);
  if (pack?.grants.includes(permission)) {
    updateCapabilityPackGrants(
      context.packId,
      pack.grants.filter((grant) => grant !== permission),
    );
  }
  refreshCapabilityCatalog();

  const declared = pack?.permissions.includes(permission) ?? false;
  if (declared && !context.retried) {
    // Re-run the shared request pipeline: prepareCapabilityRequest now sees
    // the cleared grant, asks for consent once, persists the new grant and
    // replays the request. `retried` guarantees at most one replay.
    return context.retry();
  }
  throw new CapabilityPermissionDeniedError(permission);
}

async function executeCapabilityExchange(
  packId: string,
  getPack: PackResolver | undefined,
  path: string,
  init: CapabilityApiInit | undefined,
  mode: "request" | "stream",
): Promise<CapabilityExchangeResult> {
  const attempt = async (retried: boolean): Promise<CapabilityExchangeResult> => {
    const prepared = await prepareCapabilityRequest(packId, getPack, path, init, mode);
    const response = await sendCapabilityRequest(prepared);
    return handleCapabilityResponse(response, {
      packId,
      getPack,
      prepared,
      retried,
      retry: () => attempt(true),
    });
  };
  return attempt(false);
}

async function requestCapabilityApi<T = unknown>(
  packId: string,
  getPack: PackResolver | undefined,
  path: string,
  init?: CapabilityApiInit,
): Promise<T> {
  if (typeof window === "undefined") {
    throw new CapabilityApiError(i18n.t("capability:api.packUnavailable"), {
      code: "capability_pack_unavailable",
    });
  }
  const { prepared, response } = await executeCapabilityExchange(
    packId,
    getPack,
    path,
    init,
    "request",
  );
  const payload = await response.json().catch(() => null);
  const result = unwrapCapabilityEnvelope<T>(payload);
  if (prepared.isSessionCreate) {
    notifyCapabilitySessionCreated(result, prepared.sessionWorkspaceCode);
  }
  return result;
}

async function streamCapabilityApi(
  packId: string,
  getPack: PackResolver | undefined,
  path: string,
  init?: CapabilityApiInit,
): Promise<Response> {
  if (typeof window === "undefined") {
    throw new CapabilityApiError(i18n.t("capability:api.packUnavailable"), {
      code: "capability_pack_unavailable",
    });
  }
  const { prepared, response } = await executeCapabilityExchange(
    packId,
    getPack,
    path,
    init,
    "stream",
  );
  if (prepared.isSessionCreate) {
    try {
      const payload = await response.clone().json();
      notifyCapabilitySessionCreated(unwrapCapabilityEnvelope(payload), prepared.sessionWorkspaceCode);
    } catch (error) {
      console.warn("[capability-ui] failed to read created session from stream response", error);
      window.dispatchEvent(new Event(CHAT_SESSION_UPDATED_EVENT));
    }
  }
  return response;
}

/* -------------------------------------------------------------------------- */
/* Context factories                                                          */
/* -------------------------------------------------------------------------- */

export function createCapabilityApi(
  packId: string,
  getPack?: PackResolver,
): CapabilityUiContext["api"] {
  return {
    request<T = unknown>(path: string, init?: CapabilityApiInit): Promise<T> {
      return requestCapabilityApi<T>(packId, getPack, path, init);
    },
    stream(path: string, init?: CapabilityApiInit): Promise<Response> {
      return streamCapabilityApi(packId, getPack, path, init);
    },
  };
}

export function createCapabilityContextApi(packId: string): CapabilityUiContext["context"] {
  return {
    setPageContext(context) {
      setCapabilityPageContext(packId, context);
    },
  };
}

export interface CapabilityToastOptions {
  tone?: CapabilityUiToastTone;
}

export function createCapabilityUi(packId: string): CapabilityUiContext["ui"] {
  // packId is kept in the signature for symmetry / future scoping.
  void packId;
  return {
    toast(message, options) {
      try {
        toastManager.add({
          type: options?.tone ?? "info",
          description: typeof message === "string" ? message : String(message),
        });
      } catch (error) {
        console.warn("[capability-ui] toast failed", error);
      }
    },
    confirm(message, options) {
      return requestCapabilityConfirm(message, options);
    },
    navigate(path) {
      navigateCapability(path);
    },
    FloatingPanelFrame,
  };
}

export interface CapabilityBridge {
  api: CapabilityUiContext["api"];
  chat: CapabilityUiContext["chat"];
  context: CapabilityUiContext["context"];
  ui: CapabilityUiContext["ui"];
}

/**
 * Build the bridge-backed members of a pack context. Shared by the native
 * loader and `CapabilityIframePage` (whose MessageChannel RPCs proxy here).
 */
export function createCapabilityBridge(
  packId: string,
  getPack?: PackResolver,
): CapabilityBridge {
  return {
    api: createCapabilityApi(packId, getPack),
    chat: createCapabilityChat(packId),
    context: createCapabilityContextApi(packId),
    ui: createCapabilityUi(packId),
  };
}

/** Serialise an error for MessagePort RPC responses. */
export function serializeCapabilityError(error: unknown): {
  name: string;
  message: string;
  code?: string;
  status?: number;
  data?: unknown;
  permission?: string;
} {
  if (error instanceof CapabilityApiError) {
    return {
      name: error.name,
      message: error.message,
      ...(error.code !== undefined ? { code: error.code } : {}),
      ...(error.status !== undefined ? { status: error.status } : {}),
      ...(error.data !== undefined ? { data: error.data } : {}),
      ...(error.permission !== undefined ? { permission: error.permission } : {}),
    };
  }
  if (error instanceof ApiError) {
    return {
      name: error.name,
      message: error.message,
      ...(error.code !== undefined ? { code: error.code } : {}),
      status: error.status,
      ...(error.data !== undefined ? { data: error.data } : {}),
    };
  }
  if (error instanceof Error) return { name: error.name, message: error.message };
  return { name: "Error", message: String(error) };
}
