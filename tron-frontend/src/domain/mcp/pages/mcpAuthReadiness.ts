import type { McpAuthReadiness, McpAuthReadinessStatus } from "@/domain/mcp/model";

const EXTERNAL_ACCOUNTS_HREF = "/settings/external-accounts";
const VARIABLES_HREF = "/settings/variables";
const MCP_SERVER_DETAIL_HREF = "/settings/mcp-servers/detail";
/** Base only used to parse backend-supplied local hrefs with `URL`. */
const LOCAL_HREF_ORIGIN = "http://tron.local";

export type McpReadinessActionKind = "variables" | "mcpServer" | "accounts";

export interface McpReadinessAction {
  href: string;
  kind: McpReadinessActionKind;
}

/**
 * A readiness snapshot overrides the remote health display only when the
 * backend actually sends one and it is not ready. Older backends (or servers
 * without an authorization requirement) keep the existing health behaviour.
 */
export function hasPendingMcpAuthReadiness(
  readiness: McpAuthReadiness | null | undefined,
): readiness is McpAuthReadiness {
  return Boolean(readiness && readiness.ready !== true);
}

function parseReadinessHref(href: string): URL | null {
  try {
    return new URL(href, LOCAL_HREF_ORIGIN);
  } catch {
    return null;
  }
}

function readinessActionKind(href: string): McpReadinessActionKind {
  const parsed = parseReadinessHref(href);
  if (!parsed) return "accounts";
  if (parsed.pathname === VARIABLES_HREF) return "variables";
  if (parsed.pathname === MCP_SERVER_DETAIL_HREF) return "mcpServer";
  return "accounts";
}

/**
 * Resolve where a not-ready prompt should send the user. The backend supplies
 * `actionHref` per failure (variables, the MCP OAuth detail page, or external
 * accounts); older payloads fall back to the External Accounts page.
 */
export function readinessAction(
  readiness: McpAuthReadiness | null | undefined,
): McpReadinessAction {
  const href = readiness?.actionHref?.trim() || EXTERNAL_ACCOUNTS_HREF;
  return { href, kind: readinessActionKind(href) };
}

/** Localized CTA label matching the resolved `actionHref` destination. */
export function mcpAuthReadinessActionLabel(
  readiness: McpAuthReadiness | null | undefined,
  t: (key: string, fallback: string) => string,
) {
  switch (readinessAction(readiness).kind) {
    case "variables":
      return t("pages:mcp.authReadiness.goToVariables", "Go to variables");
    case "mcpServer":
      return t("pages:mcp.authReadiness.goToMcpServer", "Authorize MCP server");
    default:
      return t("pages:mcp.authReadiness.goToAccounts", "Go to accounts");
  }
}

/**
 * Whether the readiness action would merely reopen the MCP server detail page
 * that is already on screen. The detail page hides the redundant jump button
 * in this case while keeping the status and explanation visible.
 */
export function readinessActionTargetsCurrentServer(
  readiness: McpAuthReadiness | null | undefined,
  serverCode: string,
): boolean {
  if (!serverCode) return false;
  const action = readinessAction(readiness);
  if (action.kind !== "mcpServer") return false;
  return parseReadinessHref(action.href)?.searchParams.get("serverCode") === serverCode;
}

/** Gentle tones: setup steps are informational, broken authorization is a warning. */
export function mcpAuthReadinessTone(status: McpAuthReadinessStatus): "info" | "warning" {
  switch (status) {
    case "missing_scopes":
    case "reauth_required":
      return "warning";
    default:
      return "info";
  }
}

export function mcpAuthReadinessLabel(
  status: McpAuthReadinessStatus,
  t: (key: string, fallback: string) => string,
) {
  switch (status) {
    case "ready":
      return t("pages:mcp.authReadiness.status.ready", "Ready");
    case "oauth_client_required":
      return t("pages:mcp.authReadiness.status.oauthClientRequired", "OAuth client required");
    case "account_not_connected":
      return t("pages:mcp.authReadiness.status.accountNotConnected", "Account not connected");
    case "missing_scopes":
      return t("pages:mcp.authReadiness.status.missingScopes", "Missing scopes");
    case "reauth_required":
      return t("pages:mcp.authReadiness.status.reauthRequired", "Reauthorization required");
    case "credentials_missing":
      return t("pages:mcp.authReadiness.status.credentialsMissing", "Credentials missing");
    default:
      return t("pages:mcp.authReadiness.status.notReady", "Not ready");
  }
}
