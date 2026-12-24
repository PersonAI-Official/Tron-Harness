import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useToast } from "@/components/ui/toast";
import {
  disconnectPlatformMcpOAuth,
  fetchPlatformMcpOAuthStatus,
  startPlatformMcpOAuth,
} from "@/domain/mcp/api";
import {
  disconnectPlatformMcpOAuthMock,
  getPlatformMcpOAuthStatusMock,
  startPlatformMcpOAuthMock,
} from "@/domain/mcp/mock";
import type { McpAuthKind, McpOAuthStatus } from "@/domain/mcp/model";
import { waitForOAuthAuthorization } from "@/domain/settings/model/oauthAuthorization";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { openExternalUrlInSystemBrowser } from "@/shared/desktop/openExternalUrl";

export interface McpOAuthStatePatch {
  oauthStatus: McpOAuthStatus | null;
  oauthAuthorized: boolean;
}

export interface UseMcpOAuthFlowOptions {
  serverCode: string | null;
  authKind: McpAuthKind | null;
  scopes: string[];
  onStateChange: (patch: McpOAuthStatePatch) => void;
}

/**
 * Shared OAuth-authorize/disconnect controller for the MCP edit page and the
 * read-only detail page. It reuses the external-account browser callback and
 * session polling endpoint, which is the same flow the backend starts for
 * MCP OAuth 2.1 discovery.
 */
export function useMcpOAuthFlow({
  serverCode,
  authKind,
  scopes,
  onStateChange,
}: UseMcpOAuthFlowOptions) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const onStateChangeRef = useRef(onStateChange);
  onStateChangeRef.current = onStateChange;
  const scopesRef = useRef(scopes);
  scopesRef.current = scopes;
  const dataSource = getServiceDataSource("mcp");

  const refresh = useCallback(async () => {
    if (!serverCode) return;
    try {
      const status = dataSource === "api"
        ? await fetchPlatformMcpOAuthStatus(serverCode)
        : getPlatformMcpOAuthStatusMock(serverCode);
      onStateChangeRef.current({
        oauthStatus: status,
        oauthAuthorized: status.authorized,
      });
    } catch {
      // The record already carries the last known OAuth state.
    }
  }, [dataSource, serverCode]);

  useEffect(() => {
    if (!serverCode || authKind !== "mcp_oauth") return;
    let active = true;
    const request = dataSource === "api"
      ? fetchPlatformMcpOAuthStatus(serverCode)
      : Promise.resolve(getPlatformMcpOAuthStatusMock(serverCode));
    void request
      .then((status) => {
        if (!active) return;
        onStateChangeRef.current({
          oauthStatus: status,
          oauthAuthorized: status.authorized,
        });
      })
      .catch(() => {
        // OAuth status is auxiliary metadata; the rest of the page stays usable.
      });
    return () => {
      active = false;
    };
  }, [dataSource, serverCode, authKind]);

  useEffect(() => () => {
    abortRef.current?.abort();
  }, []);

  const authorize = useCallback(async () => {
    if (!serverCode || busy) return;
    const controller = new AbortController();
    abortRef.current?.abort();
    abortRef.current = controller;
    setBusy(true);
    try {
      const requestedScopes = scopesRef.current;
      if (dataSource !== "api") {
        const session = startPlatformMcpOAuthMock(serverCode);
        const opened = await openExternalUrlInSystemBrowser(session.authorizeUrl);
        if (!opened) {
          toast.warning(
            t(
              "pages:mcp.oauth.popupBlocked",
              "The authorization page could not be opened. Allow popups and try again."
            )
          );
        }
        onStateChangeRef.current({
          oauthAuthorized: true,
          oauthStatus: {
            providerId: session.providerId,
            accountKind: session.accountKind,
            authorized: true,
            accountCode: `mcp:${serverCode}`,
            status: "connected",
            grantedScopes: requestedScopes,
            lastError: null,
          },
        });
        toast.success(t("pages:mcp.oauth.completed", "Authorization completed"));
        return;
      }

      const session = await startPlatformMcpOAuth(serverCode, requestedScopes);
      if (!session.authorizeUrl) {
        throw new Error(
          t("pages:mcp.oauth.startFailed", "MCP OAuth authorization could not be started")
        );
      }
      const opened = await openExternalUrlInSystemBrowser(session.authorizeUrl);
      if (!opened) {
        toast.warning(
          t(
            "pages:mcp.oauth.popupBlocked",
            "The authorization page could not be opened. Allow popups and try again."
          )
        );
      }
      setWaiting(true);
      const result = await waitForOAuthAuthorization(session.sessionId, {
        signal: controller.signal,
        expiresAt: session.expiresAt,
      });
      if (controller.signal.aborted || result === "ABORTED") return;
      if (result === "COMPLETED") {
        toast.success(t("pages:mcp.oauth.completed", "Authorization completed"));
        await refresh();
      } else if (result === "EXPIRED") {
        toast.error(
          t(
            "pages:mcp.oauth.expired",
            "The authorization session expired. Start the authorization again."
          )
        );
      } else {
        toast.error(
          t(
            "pages:mcp.oauth.failed",
            "Browser authorization failed. Check the provider configuration and try again."
          )
        );
      }
    } catch (error) {
      if (!controller.signal.aborted) {
        toast.error(
          error instanceof Error && error.message
            ? error.message
            : t("pages:mcp.oauth.startFailed", "MCP OAuth authorization could not be started")
        );
      }
    } finally {
      if (abortRef.current === controller) abortRef.current = null;
      if (!controller.signal.aborted) {
        setBusy(false);
        setWaiting(false);
      }
    }
  }, [busy, dataSource, refresh, serverCode, t, toast]);

  const disconnect = useCallback(async () => {
    if (!serverCode || busy) return;
    setBusy(true);
    try {
      if (dataSource === "api") {
        const result = await disconnectPlatformMcpOAuth(serverCode);
        if (!result.disconnected) {
          toast.error(
            t(
              "pages:mcp.oauth.disconnectFailed",
              "MCP OAuth authorization could not be disconnected"
            )
          );
          return;
        }
        await refresh();
      } else {
        disconnectPlatformMcpOAuthMock(serverCode);
        onStateChangeRef.current({ oauthAuthorized: false, oauthStatus: null });
      }
      toast.success(
        t("pages:mcp.oauth.disconnectedToast", "MCP OAuth authorization disconnected")
      );
    } catch (error) {
      toast.error(
        error instanceof Error && error.message
          ? error.message
          : t(
              "pages:mcp.oauth.disconnectFailed",
              "MCP OAuth authorization could not be disconnected"
            )
      );
    } finally {
      setBusy(false);
    }
  }, [busy, dataSource, refresh, serverCode, t, toast]);

  return { busy, waiting, authorize, disconnect, refresh };
}
