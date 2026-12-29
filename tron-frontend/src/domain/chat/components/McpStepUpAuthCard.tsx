import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { McpStepUpAuthLabels } from "@personai/agent-ui-chat-core";
import { McpStepUpAuthCard as SharedMcpStepUpAuthCard } from "@personai/agent-ui-chat-react";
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

/**
 * Thin Tron host wrapper around `@personai/agent-ui-chat-react`'s
 * `McpStepUpAuthCard`. Owns OAuth session startup, polling, browser opening,
 * i18n labels, and toasts.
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

  useEffect(
    () => () => {
      abortRef.current?.abort();
    },
    [],
  );

  const labels = useMemo<McpStepUpAuthLabels>(
    () => ({
      ariaLabel: t("chat.mcpStepUp.ariaLabel", "Additional MCP authorization"),
      title: t("chat.mcpStepUp.title", "Additional MCP authorization"),
      badge: t("chat.mcpStepUp.badge", "403 insufficient_scope"),
      source: (server) =>
        t("chat.mcpStepUp.source", "From MCP server {{server}}", { server }),
      missingScopes: t("chat.mcpStepUp.missingScopes", "Missing permissions"),
      openLink: t(
        "chat.mcpStepUp.openLink",
        "Open the authorization page again",
      ),
      later: t("chat.mcpStepUp.later", "Later"),
      authorizing: t(
        "chat.mcpStepUp.authorizing",
        "Waiting for authorization...",
      ),
      authorize: t("chat.mcpStepUp.authorize", "Grant missing permissions"),
      authorizeFailed: t(
        "chat.mcpStepUp.startFailed",
        "The additional authorization could not be started.",
      ),
      popupBlocked: t(
        "chat.mcpStepUp.popupBlocked",
        "The browser page could not be opened. Use the link below to continue.",
      ),
    }),
    [t],
  );

  async function handleOpenUrl(url: string): Promise<boolean> {
    const opened = await openExternalUrlInSystemBrowser(url);
    if (!opened) {
      toast.warning(
        t(
          "chat.mcpStepUp.popupBlocked",
          "The browser page could not be opened. Use the link below to continue.",
        ),
      );
    }
    return opened;
  }

  async function authorize() {
    if (busy) return;
    setError(null);
    setAuthorizeUrl(null);
    if (!isMcpOAuth && !request.providerId) {
      setError(
        t(
          "chat.mcpStepUp.missingProvider",
          "This authorization request is missing its provider reference.",
        ),
      );
      return;
    }
    if (isMcpOAuth && !request.serverCode) {
      setError(
        t(
          "chat.mcpStepUp.missingServer",
          "This authorization request is missing the MCP server code.",
        ),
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
            request.missingScopes.length > 0 ? request.missingScopes : undefined,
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
          t(
            "chat.mcpStepUp.startFailed",
            "The additional authorization could not be started.",
          ),
        );
      }
      setAuthorizeUrl(session.authorizeUrl);
      await handleOpenUrl(session.authorizeUrl);
      const result = await waitForOAuthAuthorization(session.sessionId, {
        signal: controller.signal,
        expiresAt: session.expiresAt,
      });
      if (controller.signal.aborted || result === "ABORTED") return;
      if (result === "COMPLETED") {
        toast.success(
          t(
            "chat.mcpStepUp.completed",
            "Additional permissions granted. Retry the MCP operation to continue.",
          ),
        );
        onResolved();
      } else if (result === "EXPIRED") {
        setError(
          t(
            "chat.mcpStepUp.expired",
            "The authorization session expired. Start the authorization again.",
          ),
        );
      } else {
        setError(
          t(
            "chat.mcpStepUp.failed",
            "The additional authorization did not complete.",
          ),
        );
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        setError(
          reason instanceof Error && reason.message
            ? reason.message
            : t(
                "chat.mcpStepUp.startFailed",
                "The additional authorization could not be started.",
              ),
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
    <SharedMcpStepUpAuthCard
      request={request}
      authorizeUrl={authorizeUrl}
      busy={busy}
      error={error}
      labels={labels}
      onAuthorize={authorize}
      onOpenUrl={handleOpenUrl}
      onDismiss={dismiss}
    />
  );
}
