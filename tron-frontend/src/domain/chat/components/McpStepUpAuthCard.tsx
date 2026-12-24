import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { useToast } from "@/components/ui/toast";
import { startPlatformMcpOAuth } from "@/domain/mcp/api/mcpApi";
import { startAuthorization } from "@/domain/settings/api/externalAccountApi";
import { waitForOAuthAuthorization } from "@/domain/settings/model/oauthAuthorization";
import { openExternalUrlInSystemBrowser } from "@/shared/desktop/openExternalUrl";
import type { McpStepUpAuthInteraction } from "@/domain/chat/model/mcpInteraction";

export interface McpStepUpAuthCardProps {
  request: McpStepUpAuthInteraction;
  /** Called after authorization completed, so the host can drop the card. */
  onResolved: () => void;
  onDismiss: () => void;
}

function isOpenableUrl(raw: string | null | undefined) {
  if (!raw) return false;
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "https:" || parsed.protocol === "http:";
  } catch {
    return false;
  }
}

/**
 * Chat-side `403 insufficient_scope` follow-up: shows the missing scopes and
 * starts the matching browser authorization in one click. External-account
 * bindings reuse the account authorization flow; Mcp OAuth uses the MCP
 * server's OAuth 2.1 discovery entry.
 */
export function McpStepUpAuthCard({
  request,
  onResolved,
  onDismiss,
}: McpStepUpAuthCardProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [authorizeUrl, setAuthorizeUrl] = useState<string | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const isMcpOAuth =
    request.accountKind === "mcp_oauth" || request.providerId.startsWith("mcp:");
  const serverLabel = request.serverName ?? request.serverCode;

  useEffect(() => () => {
    abortRef.current?.abort();
  }, []);

  async function authorize() {
    if (busy) return;
    setError(null);
    setAuthorizeUrl(null);
    if (!isMcpOAuth && !request.providerId) {
      setError(
        t(
          "chat.mcpStepUp.missingProvider",
          "This authorization request is missing its provider reference."
        )
      );
      return;
    }
    if (isMcpOAuth && !request.serverCode) {
      setError(
        t(
          "chat.mcpStepUp.missingServer",
          "This authorization request is missing the MCP server code."
        )
      );
      return;
    }
    const controller = new AbortController();
    abortRef.current?.abort();
    abortRef.current = controller;
    setBusy(true);
    try {
      const session = isMcpOAuth
        ? await startPlatformMcpOAuth(
            request.serverCode ?? "",
            request.missingScopes.length > 0 ? request.missingScopes : undefined
          )
        : await startAuthorization({
            providerId: request.providerId,
            requestedScopes:
              request.missingScopes.length > 0 ? request.missingScopes : undefined,
            signal: controller.signal,
          });
      if (controller.signal.aborted) return;
      if (!session.authorizeUrl) {
        throw new Error(
          t("chat.mcpStepUp.startFailed", "The additional authorization could not be started.")
        );
      }
      setAuthorizeUrl(session.authorizeUrl);
      const opened = await openExternalUrlInSystemBrowser(session.authorizeUrl);
      if (!opened) {
        toast.warning(
          t(
            "chat.mcpStepUp.popupBlocked",
            "The browser page could not be opened. Use the link below to continue."
          )
        );
      }
      const result = await waitForOAuthAuthorization(session.sessionId, {
        signal: controller.signal,
        expiresAt: session.expiresAt,
      });
      if (controller.signal.aborted || result === "ABORTED") return;
      if (result === "COMPLETED") {
        toast.success(
          t(
            "chat.mcpStepUp.completed",
            "Additional permissions granted. Retry the MCP operation to continue."
          )
        );
        onResolved();
      } else if (result === "EXPIRED") {
        setError(
          t(
            "chat.mcpStepUp.expired",
            "The authorization session expired. Start the authorization again."
          )
        );
      } else {
        setError(
          t("chat.mcpStepUp.failed", "The additional authorization did not complete.")
        );
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        setError(
          reason instanceof Error && reason.message
            ? reason.message
            : t("chat.mcpStepUp.startFailed", "The additional authorization could not be started.")
        );
      }
    } finally {
      if (abortRef.current === controller) abortRef.current = null;
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  function dismiss() {
    abortRef.current?.abort();
    onDismiss();
  }

  return (
    <Card
      size="sm"
      role="region"
      aria-label={t("chat.mcpStepUp.ariaLabel", "Additional MCP authorization required")}
      data-theme-part="mcp-step-up-auth-card"
      className="mx-1 mb-2 w-[calc(100%-0.5rem)] overflow-hidden py-0"
    >
      <CardContent className="max-h-[min(50dvh,24rem)] space-y-3 overflow-y-auto p-4">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="min-w-0 space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="text-sm font-semibold leading-5 text-[var(--color-on-surface)]">
                {t("chat.mcpStepUp.title", "Additional authorization required")}
              </h3>
              <Badge variant="warning">
                {t("chat.mcpStepUp.badge", "403 insufficient_scope")}
              </Badge>
            </div>
            <p className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {serverLabel
                ? t("chat.mcpStepUp.source", "From MCP server {{server}}", { server: serverLabel })
                : null}
              {serverLabel && request.providerId ? " · " : null}
              {request.providerId ? (
                <span className="break-all font-mono">{request.providerId}</span>
              ) : null}
            </p>
          </div>
        </div>

        {request.message ? (
          <p className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-on-surface)]">
            {request.message}
          </p>
        ) : null}

        {request.missingScopes.length > 0 ? (
          <div className="space-y-1.5">
            <p className="text-xs font-medium uppercase tracking-[0.04em] text-[var(--color-on-surface-variant)]">
              {t("chat.mcpStepUp.missingScopes", "Missing permissions")}
            </p>
            <ul className="space-y-1">
              {request.missingScopes.map((scope) => (
                <li
                  key={scope}
                  className="break-all rounded bg-[var(--color-surface-container-low)] px-2 py-1 font-mono text-xs leading-5 text-[var(--color-on-surface)]"
                >
                  {scope}
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        {authorizeUrl && isOpenableUrl(authorizeUrl) ? (
          <p className="break-all text-xs leading-5">
            <a
              href={authorizeUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="text-[var(--color-accent)] underline underline-offset-2"
            >
              {t("chat.mcpStepUp.openLink", "Open the authorization page again")}
            </a>
          </p>
        ) : null}

        {error ? (
          <p role="alert" className="break-words text-xs leading-5 text-[var(--color-error)]">
            {error}
          </p>
        ) : null}

        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button type="button" variant="ghost" size="sm" onClick={dismiss}>
            {t("chat.mcpStepUp.later", "Later")}
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={busy}
            aria-busy={busy}
            onClick={() => { void authorize(); }}
          >
            {busy
              ? t("chat.mcpStepUp.authorizing", "Waiting for authorization...")
              : t("chat.mcpStepUp.authorize", "Grant missing permissions")}
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
