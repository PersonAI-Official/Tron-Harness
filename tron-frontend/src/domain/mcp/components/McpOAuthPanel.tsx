import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { McpOAuthStatus } from "@/domain/mcp/model";

export interface McpOAuthPanelProps {
  serverCode: string | null;
  authorized: boolean;
  status: McpOAuthStatus | null;
  busy?: boolean;
  waiting?: boolean;
  onAuthorize?: () => void;
  onDisconnect?: () => void;
}

/**
 * MCP OAuth 2.1 discovery entry: one-click browser authorization and the
 * current connection state (with an explicit disconnect action).
 */
export function McpOAuthPanel({
  serverCode,
  authorized,
  status,
  busy = false,
  waiting = false,
  onAuthorize,
  onDisconnect,
}: McpOAuthPanelProps) {
  const { t } = useTranslation(["pages"]);
  const failed = status?.status === "revoked" || Boolean(status?.lastError);
  const badgeVariant = authorized ? "success" : failed ? "warning" : "outline";
  const statusLabel = authorized
    ? t("pages:mcp.oauth.connected", "Authorized")
    : failed
    ? t("pages:mcp.oauth.attention", "Authorization required")
    : t("pages:mcp.oauth.disconnected", "Not authorized");

  return (
    <div
      className="grid gap-3 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-3 py-3"
      data-theme-part="mcp-oauth-panel"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <p className="text-sm font-medium text-[var(--color-on-surface)]">
            {t("pages:mcp.oauth.title", "MCP OAuth 2.1 auto discovery")}
          </p>
          <p className="mt-1 text-xs leading-5 text-[var(--color-on-surface-variant)]">
            {t(
              "pages:mcp.oauth.description",
              "Discovers the protected resource metadata and authorization server, then opens the browser to finish the PKCE authorization."
            )}
          </p>
        </div>
        <Badge variant={badgeVariant}>{statusLabel}</Badge>
      </div>

      {status?.providerId || status?.accountCode ? (
        <div className="grid gap-1 text-xs text-[var(--color-on-surface-variant)]">
          {status?.providerId ? (
            <p className="break-all font-mono">{status.providerId}</p>
          ) : null}
          {status?.accountCode ? (
            <p className="break-all font-mono">
              {t("pages:mcp.oauth.account", "Account")}: {status.accountCode}
            </p>
          ) : null}
        </div>
      ) : null}

      {status?.grantedScopes?.length ? (
        <p className="break-words text-xs leading-5 text-[var(--color-on-surface-variant)]">
          {t("pages:mcp.oauth.grantedScopes", "Granted scopes")}: {status.grantedScopes.join(", ")}
        </p>
      ) : null}

      {status?.lastError ? (
        <p role="alert" className="break-words text-xs leading-5 text-[var(--color-error)]">
          {status.lastError}
        </p>
      ) : null}

      {waiting ? (
        <p role="status" className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
          {t(
            "pages:mcp.oauth.waiting",
            "Waiting for the browser authorization to complete. Return here after approving access."
          )}
        </p>
      ) : null}

      {serverCode ? (
        <div className="flex flex-wrap items-center gap-2">
          {onAuthorize ? (
            <Button
              size="sm"
              disabled={busy}
              aria-busy={busy}
              onClick={onAuthorize}
            >
              {busy
                ? t("pages:mcp.oauth.starting", "Starting authorization...")
                : authorized
                ? t("pages:mcp.oauth.reauthorize", "Authorize again")
                : t("pages:mcp.oauth.authorize", "Authorize with browser")}
            </Button>
          ) : null}
          {authorized && onDisconnect ? (
            <Button
              size="sm"
              variant="outline"
              className="text-[var(--color-error)]"
              disabled={busy}
              onClick={onDisconnect}
            >
              {t("pages:mcp.oauth.disconnect", "Disconnect")}
            </Button>
          ) : null}
        </div>
      ) : (
        <p className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
          {t(
            "pages:mcp.oauth.saveFirst",
            "Save this MCP server first, then reopen it to start the browser authorization."
          )}
        </p>
      )}
    </div>
  );
}
