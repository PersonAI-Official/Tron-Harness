import {
  useEffect,
  useRef,
  useState,
} from "react";
import type { ReactNode } from "react";
import { Info } from "lucide-react";
import {
  Navigate,
  useNavigate,
  useSearchParams,
} from "react-router";
import { useTranslation } from "react-i18next";

import {
  fetchPlatformMcpServer,
  verifyPlatformMcpServer,
} from "@/domain/mcp/api";
import {
  getPlatformMcpServerMock,
  verifyPlatformMcpServerMock,
} from "@/domain/mcp/mock";
import type {
  McpAuthKind,
  PlatformMcpServerRecord,
} from "@/domain/mcp/model";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { Field } from "@/components/forms";
import {
  PageHeader,
  SurfaceCard,
  useLocaleFormatters,
} from "@/shared";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { McpSkillsPreviewList } from "../components/McpSkillsPreviewList";
import { McpOAuthPanel } from "../components/McpOAuthPanel";
import { useMcpOAuthFlow } from "../hooks/useMcpOAuthFlow";

import {
  formatPlatformMcpEndpoint,
  formatPlatformMcpTransportLabel,
  platformMcpServerEnabledTone,
  platformMcpServerStateTone,
} from "./mcpServerPageHelpers";
import {
  hasPendingMcpAuthReadiness,
  mcpAuthReadinessActionLabel,
  mcpAuthReadinessLabel,
  mcpAuthReadinessTone,
  readinessAction,
  readinessActionTargetsCurrentServer,
} from "./mcpAuthReadiness";

function healthLabel(status: PlatformMcpServerRecord["lastHealthStatus"]) {
  return status.replaceAll("_", " ");
}

function authKindLabel(authKind: McpAuthKind, t: (key: string, fallback: string) => string) {
  switch (authKind) {
    case "bearer_static":
      return t("pages:mcp.form.authKinds.bearer_static", "Static Bearer");
    case "external_account":
      return t("pages:mcp.form.authKinds.external_account", "Bind external account");
    case "mcp_oauth":
      return t("pages:mcp.form.authKinds.mcp_oauth", "MCP OAuth 2.1 discovery");
    default:
      return t("pages:mcp.form.none", "None");
  }
}

function elicitationModeLabel(mode: PlatformMcpServerRecord["elicitationMode"], t: (key: string, fallback: string) => string) {
  switch (mode) {
    case "disabled":
      return t("pages:mcp.form.elicitationModes.disabled", "Disabled");
    case "fallback_on_headless":
      return t("pages:mcp.form.elicitationModes.fallback_on_headless", "Fallback on headless");
    default:
      return t("pages:mcp.form.elicitationModes.auto", "Auto");
  }
}

function ReadValue({ children }: { children?: ReactNode }) {
  const { t } = useTranslation(["pages"]);
  return (
    <div className="min-h-6 text-sm leading-6 text-[var(--color-on-surface)] break-words">
      {children || t("pages:mcp.form.none", "None")}
    </div>
  );
}

function ReadCodeBlock({ children }: { children: string[] }) {
  if (!children.length) {
    return <ReadValue />;
  }

  return (
    <div className="rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-3">
      <pre className="whitespace-pre-wrap break-words font-mono text-sm leading-6 text-[var(--color-on-surface)]">{children.join("\n")}</pre>
    </div>
  );
}

function ReadKeyValueBlock({ entries }: { entries: Array<[string, string]> }) {
  if (!entries.length) {
    return <ReadValue />;
  }

  return (
    <div className="rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-3">
      <div className="space-y-1 font-mono text-sm leading-6 text-[var(--color-on-surface)]">
        {entries.map(([key, value]) => (
          <div key={key} className="break-words">
            {key} = {value}
          </div>
        ))}
      </div>
    </div>
  );
}

export function PlatformMcpServerDetailsPage() {
  const { t } = useTranslation(["pages"]);
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const toast = useToast();
  const { formatDateTime } = useLocaleFormatters();
  const dataSource = getServiceDataSource("mcp");
  const serverCode = searchParams.get("serverCode") ?? "";
  const [record, setRecord] = useState<PlatformMcpServerRecord | null>(null);
  const [loading, setLoading] = useState(false);
  const [verifying, setVerifying] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);
  const previousOAuthAuthorizedRef = useRef<{ serverCode: string; authorized: boolean } | null>(null);
  const oauthFlow = useMcpOAuthFlow({
    serverCode: record?.serverCode ?? null,
    authKind: record?.authKind ?? null,
    scopes: record?.authPayload?.scopes ?? [],
    onStateChange: (patch) => {
      setRecord((previous) => (previous ? { ...previous, ...patch } : previous));
    },
  });

  useEffect(() => {
    if (!serverCode) return;

    let active = true;

    async function loadServer() {
      setLoading(true);
      try {
        const nextRecord = dataSource === "api"
          ? await fetchPlatformMcpServer(serverCode)
          : getPlatformMcpServerMock(serverCode);
        if (active) {
          setRecord(nextRecord);
        }
      } catch (error) {
        if (active) {
          toast.error(error instanceof Error ? error.message : t("pages:mcp.errors.load", "Platform MCP server could not be loaded"));
        }
      } finally {
        if (active) {
          setLoading(false);
        }
      }
    }

    void loadServer();

    return () => {
      active = false;
    };
  }, [dataSource, reloadToken, serverCode, toast]);

  // After an MCP OAuth authorization succeeds, re-read the record so the
  // readiness snapshot (and therefore the health display) reflects the newly
  // connected account instead of keeping a stale "not authorized" state.
  useEffect(() => {
    if (!record || record.authKind !== "mcp_oauth") return;
    const previous = previousOAuthAuthorizedRef.current;
    previousOAuthAuthorizedRef.current = {
      serverCode: record.serverCode,
      authorized: record.oauthAuthorized,
    };
    if (
      previous
      && previous.serverCode === record.serverCode
      && !previous.authorized
      && record.oauthAuthorized
    ) {
      setReloadToken((value) => value + 1);
    }
  }, [record]);

  if (!serverCode) {
    return <Navigate replace to="/settings/mcp-servers" />;
  }

  if (!record && loading) {
    return (
      <>
        <PageHeader
          breadcrumbs={[{ label: t("pages:mcp.title", "MCP Servers"), href: "/settings/mcp-servers" }, { label: t("pages:variables.loading", "Loading") }]}
          title={t("pages:mcp.detailTitle", "Platform MCP Server Detail")}
        />
        <SurfaceCard>{t("pages:mcp.loading", "Loading platform MCP server...")}</SurfaceCard>
      </>
    );
  }

  if (!record) {
    return (
      <>
        <PageHeader
          breadcrumbs={[{ label: t("pages:mcp.title", "MCP Servers"), href: "/settings/mcp-servers" }, { label: t("pages:variables.notFound", "Not Found") }]}
          title={t("pages:mcp.detailTitle", "Platform MCP Server Detail")}
        />
        <SurfaceCard>{t("pages:mcp.notFound", "Platform MCP server not found.")}</SurfaceCard>
      </>
    );
  }

  const recordReadiness = record.authReadiness;
  const pendingReadiness = hasPendingMcpAuthReadiness(recordReadiness) ? recordReadiness : null;
  const readinessDescription = pendingReadiness
    ? pendingReadiness.message?.trim()
      || t(
        "pages:mcp.authReadiness.hint",
        "This MCP server is not ready yet. Complete the required setup, then verify the server again.",
      )
    : "";
  const pendingAction = pendingReadiness ? readinessAction(pendingReadiness) : null;
  // An MCP OAuth server points at its own detail page: the jump would be a
  // no-op, so keep only the status/description there.
  const showPendingAction = pendingReadiness !== null
    && !readinessActionTargetsCurrentServer(pendingReadiness, record.serverCode);

  async function handleVerify() {
    if (!record || verifying) return;
    setVerifying(true);
    try {
      const verified = dataSource === "api"
        ? await verifyPlatformMcpServer(record.serverCode)
        : verifyPlatformMcpServerMock(record.serverCode);
      setRecord(verified);
      toast.success(t("pages:mcp.messages.verified", "{{name}} verified", { name: verified.name }));
    } catch (error) {
      toast.error(
        error instanceof Error && error.message
          ? error.message
          : t("pages:mcp.errors.verify", "Verify failed"),
      );
    } finally {
      setVerifying(false);
    }
  }

  const detailHeader = record.transportKind === "streamable_http"
    ? [
      [t("pages:mcp.detail.url", "URL"), record.url],
      [t("pages:mcp.detail.authKind", "Auth Kind"), authKindLabel(record.authKind, t)],
      ...(record.authKind === "bearer_static" ? [[t("pages:mcp.detail.tokenRef", "Bearer token variable ref"), record.authPayload?.tokenRef ?? ""]] : []),
      ...(record.authKind === "external_account"
        ? [
          [t("pages:mcp.form.accountKind", "External account kind"), record.authPayload?.accountKind ?? ""],
          [t("pages:mcp.form.authScopes", "Requested scopes"), (record.authPayload?.scopes ?? []).join(", ")],
        ]
        : []),
      ...(record.authKind === "mcp_oauth"
        ? [[t("pages:mcp.form.authScopes", "Requested scopes"), (record.authPayload?.scopes ?? []).join(", ")]]
        : []),
    ]
    : [
      [t("pages:mcp.form.command", "Command"), record.command],
      [t("pages:mcp.form.workingDirectory", "Working directory"), record.workingDirectory ?? ""],
    ];

  return (
    <>
      <PageHeader
        breadcrumbs={[
          { label: t("pages:mcp.title", "MCP Servers"), href: "/settings/mcp-servers" },
          { label: record.name },
        ]}
        title={record.name}
        actions={(
          <>
            <Button
              variant="outline"
              disabled={verifying}
              aria-busy={verifying}
              onClick={() => void handleVerify()}
            >
              {verifying
                ? t("pages:mcp.actions.verifying", "Verifying...")
                : t("pages:mcp.actions.verify", "Verify")}
            </Button>
            <Button variant="secondary" onClick={() => navigate(`/settings/mcp-servers/edit?serverCode=${encodeURIComponent(record.serverCode)}`)}>

              {t("pages:mcp.actions.edit", "Edit")}
            </Button>
          </>
        )}
      />

      <div className="max-w-5xl space-y-6">
        {pendingReadiness ? (
          <div
            role="status"
            data-theme-part="mcp-auth-readiness-notice"
            className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-4 py-3"
          >
            <div className="flex min-w-0 items-start gap-2">
              <Info size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-[var(--color-on-surface-variant)]" />
              <div className="min-w-0 space-y-1">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge variant={mcpAuthReadinessTone(pendingReadiness.status)}>
                    {mcpAuthReadinessLabel(pendingReadiness.status, t)}
                  </Badge>
                  {pendingReadiness.providerName ? (
                    <span className="text-sm text-[var(--color-on-surface-variant)]">
                      {pendingReadiness.providerName}
                    </span>
                  ) : null}
                </div>
                <p className="break-words text-sm text-[var(--color-on-surface-variant)]">
                  {readinessDescription}
                </p>
              </div>
            </div>
            {pendingAction && showPendingAction ? (
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => navigate(pendingAction.href)}
              >
                {mcpAuthReadinessActionLabel(pendingReadiness, t)}
              </Button>
            ) : null}
          </div>
        ) : null}
        <SurfaceCard className="space-y-6">
          <div className="grid gap-4 md:grid-cols-3">
            <Field label={t("pages:mcp.form.serverCode", "Server Code")}>
              <ReadValue>
                <code>{record.serverCode}</code>
              </ReadValue>
            </Field>
            <Field label={t("pages:mcp.form.transport", "Transport")}>
              <ReadValue>{formatPlatformMcpTransportLabel(record.transportKind)}</ReadValue>
            </Field>
            <Field label={t("pages:mcp.detail.endpoint", "Endpoint")}>
              <ReadValue>{formatPlatformMcpEndpoint(record)}</ReadValue>
            </Field>
            <Field label={t("pages:mcp.detail.enabled", "Enabled")}>
              <Badge variant={platformMcpServerEnabledTone(record.enabled)}>
                {record.enabled ? t("pages:mcp.detail.enabledValue", "Enabled") : t("pages:mcp.detail.disabledValue", "Disabled")}
              </Badge>
            </Field>
            <Field label={t("pages:mcp.detail.health", "Health")}>
              {pendingReadiness ? (
                <Badge
                  variant={mcpAuthReadinessTone(pendingReadiness.status)}
                  title={pendingReadiness.message ?? undefined}
                >
                  {mcpAuthReadinessLabel(pendingReadiness.status, t)}
                </Badge>
              ) : (
                <Badge variant={platformMcpServerStateTone(record.lastHealthStatus)}>
                  {healthLabel(record.lastHealthStatus)}
                </Badge>
              )}
            </Field>
            <Field label={t("pages:mcp.detail.created", "Created")}>
              <ReadValue>
                {formatDateTime(record.createdAt, {
                  dateStyle: "medium",
                  timeStyle: "short",
                })}
              </ReadValue>
            </Field>
            <Field label={t("pages:mcp.detail.updated", "Updated")}>
              <ReadValue>
                {formatDateTime(record.updatedAt, {
                  dateStyle: "medium",
                  timeStyle: "short",
                })}
              </ReadValue>
            </Field>
            <Field label={t("pages:mcp.detail.protocolVersion", "Negotiated MCP protocol version")}>
              <ReadValue>
                {record.mcpProtocolVersion ?? t("pages:mcp.detail.protocolVersionUnknown", "Not negotiated")}
              </ReadValue>
            </Field>
            <Field label={t("pages:mcp.form.elicitationMode", "Elicitation mode")}>
              <ReadValue>{elicitationModeLabel(record.elicitationMode, t)}</ReadValue>
            </Field>
            <Field label={t("pages:mcp.form.skillsEnabled", "Load Skills offered by this MCP server")}>
              <Badge variant={record.skillsEnabled ? "success" : "outline"}>
                {record.skillsEnabled
                  ? t("pages:mcp.detail.skillsEnabledValue", "Enabled")
                  : t("pages:mcp.detail.skillsDisabledValue", "Disabled")}
              </Badge>
            </Field>
          </div>

          <div className="space-y-3">
            <Field label={t("pages:mcp.form.description", "Description")}>
              <ReadValue>{record.description}</ReadValue>
            </Field>
          </div>
        </SurfaceCard>

        <SurfaceCard className="space-y-6">
          <div className="grid gap-6 md:grid-cols-2">
            {detailHeader.map(([label, value]) => (
              <Field key={label} label={label}>
                <ReadValue>{value}</ReadValue>
              </Field>
            ))}
          </div>

          {record.transportKind === "streamable_http" ? (
            <div className="space-y-6">
              <div className="grid gap-6 md:grid-cols-2">
                <Field label={t("pages:mcp.form.headers", "Headers")}>
                  <ReadKeyValueBlock entries={Object.entries(record.headers)} />
                </Field>
                <Field label={t("pages:mcp.form.headerRefs", "Header variable refs")}>
                  <ReadKeyValueBlock entries={Object.entries(record.headersVariableRefs)} />
                </Field>
              </div>
            </div>
          ) : (
            <div className="space-y-6">
              <Field label={t("pages:mcp.form.arguments", "Arguments")}>
                <ReadCodeBlock children={record.args} />
              </Field>
              <Field label={t("pages:mcp.form.environment", "Environment variables")}>
                <ReadKeyValueBlock entries={Object.entries(record.envVariableRefs)} />
              </Field>
              <Field label={t("pages:mcp.form.passthrough", "Environment variable passthrough")}>
                <ReadCodeBlock children={record.envPassthroughRefs} />
              </Field>
            </div>
          )}
        </SurfaceCard>

        {record.transportKind === "streamable_http" ? (
          <SurfaceCard className="space-y-6">
            <div className="grid gap-6 md:grid-cols-2">
              <Field label={t("pages:mcp.form.fallbackUrl", "Fallback URL")}>
                <ReadValue>{record.fallbackUrl ?? ""}</ReadValue>
              </Field>
            </div>
            {record.authKind === "mcp_oauth" ? (
              <McpOAuthPanel
                serverCode={record.serverCode}
                authorized={record.oauthAuthorized}
                status={record.oauthStatus}
                busy={oauthFlow.busy}
                waiting={oauthFlow.waiting}
                onAuthorize={() => { void oauthFlow.authorize(); }}
                onDisconnect={() => { void oauthFlow.disconnect(); }}
              />
            ) : null}
          </SurfaceCard>
        ) : null}

        <SurfaceCard className="space-y-4">
          <McpSkillsPreviewList skills={record.discoveredSkillsPreview} />
        </SurfaceCard>

        <SurfaceCard className="space-y-3">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <h2 className="text-lg font-semibold">
                {t("pages:mcp.verification.title", "Verification result")}
              </h2>
              <p className="mt-1 text-sm text-[var(--color-on-surface-variant)]">
                {t(
                  "pages:mcp.verification.description",
                  "Current configuration verified against the platform MCP runtime.",
                )}
              </p>
            </div>
            {pendingReadiness ? (
              <Badge variant={mcpAuthReadinessTone(pendingReadiness.status)}>
                {mcpAuthReadinessLabel(pendingReadiness.status, t)}
              </Badge>
            ) : (
              <Badge variant={platformMcpServerStateTone(record.lastHealthStatus)}>
                {healthLabel(record.lastHealthStatus)}
              </Badge>
            )}
          </div>
          <p className="text-sm text-[var(--color-on-surface)]">
            {pendingReadiness
              ? readinessDescription
              : record.lastHealthMessage ?? t("pages:mcp.verification.noIssues", "No issues reported.")}
          </p>
          {record.lastHealthCheckedAt ? (
            <p className="text-xs text-[var(--color-on-surface-variant)]">
              {t("pages:mcp.verification.checked", "Checked")} {formatDateTime(record.lastHealthCheckedAt, {
                dateStyle: "medium",
                timeStyle: "short",
              })}
            </p>
          ) : null}
        </SurfaceCard>
      </div>
    </>
  );
}
