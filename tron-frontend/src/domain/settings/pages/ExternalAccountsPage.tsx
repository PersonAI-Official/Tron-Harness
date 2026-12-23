import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { Link } from "react-router";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { IdCard, LoaderCircle, TriangleAlert } from "lucide-react";

import { ConfirmDialog } from "@/components/confirm-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useToast } from "@/components/ui/toast";
import { PageHeader } from "@/shared";
import { isApiError } from "@/shared/api/httpClient";
import { DesktopBridge } from "@/shared/desktop/DesktopBridge";
import {
  disconnect as disconnectAccount,
  getAuthorization,
  isOrphanProvider,
  listAccounts,
  listProviders,
  readRevokeFailure,
  setDefault as setDefaultAccount,
  startAuthorization,
  type ExternalAccountProviderView,
  type ExternalAccountView,
} from "../api/externalAccountApi";

/** Poll interval while waiting for the browser authorization to finish. */
const AUTHORIZATION_POLL_INTERVAL_MS = 1500;

const CAPABILITY_CENTER_PATH = "/settings/capability-packs";

type AuthorizationOutcome = "COMPLETED" | "FAILED" | "EXPIRED";

interface AuthorizationFlow {
  sessionId: string;
  authorizeUrl: string;
  expiresAt: number;
  providerId: string;
}

/**
 * Open disconnect request. A failed revoke (HTTP 409) keeps the dialog open and
 * switches it to the force step instead of reporting a generic failure.
 */
type DisconnectRequest =
  | { mode: "revoke"; account: ExternalAccountView }
  | { mode: "force"; accountCode: string; name: string; reason: string };

function requiredScopesOf(provider: ExternalAccountProviderView): string[] {
  return [...new Set(provider.requiredByPacks.flatMap((pack) => pack.scopes))];
}

function missingScopesOf(provider: ExternalAccountProviderView, account: ExternalAccountView): string[] {
  const granted = new Set(account.grantedScopes);
  return requiredScopesOf(provider).filter((scope) => !granted.has(scope));
}

function statusVariant(status: ExternalAccountView["status"]) {
  switch (status) {
    case "CONNECTED":
      return "success" as const;
    case "AUTH_REQUIRED":
      return "warning" as const;
    default:
      return "error" as const;
  }
}

function errorMessage(error: unknown, fallback: string) {
  return error instanceof Error && error.message ? error.message : fallback;
}

/** Backend timestamps are epoch milliseconds; tolerate seconds if a server sends them. */
function toEpochMs(value: number) {
  return value > 0 && value < 1e11 ? value * 1000 : value;
}

/** Long OAuth scope URLs shrink to their last path segment (`.../gmail.readonly` → `gmail.readonly`). */
function scopeTail(scope: string): string {
  if (!/^https?:\/\//i.test(scope)) return scope;
  const path = scope.split(/[?#]/, 1)[0].trim().replace(/\/+$/, "");
  return path.slice(path.lastIndexOf("/") + 1) || scope;
}

/** Provider scope names first, then the OpenID Connect defaults, then the shortened scope id. */
function createScopeLabel(provider: ExternalAccountProviderView, t: TFunction<"pages">) {
  const names = new Map(provider.scopes.map((scope) => [scope.id, scope.name]));
  const defaults = new Map<string, string>([
    ["openid", t("externalAccounts.defaultScopes.openid")],
    ["userinfo.email", t("externalAccounts.defaultScopes.userinfo.email")],
    ["userinfo.profile", t("externalAccounts.defaultScopes.userinfo.profile")],
  ]);
  return (scope: string) =>
    names.get(scope) ?? defaults.get(scope) ?? defaults.get(scopeTail(scope)) ?? scopeTail(scope);
}

function accountLabel(account: ExternalAccountView) {
  return account.displayLabel || account.displayName || account.accountCode;
}

export function ExternalAccountsPage() {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const desktopBridge = useMemo(() => new DesktopBridge(), []);
  const [providers, setProviders] = useState<ExternalAccountProviderView[]>([]);
  const [accounts, setAccounts] = useState<ExternalAccountView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  // The authorization flow is independent of the list above: refreshing the
  // providers must never drop the waiting banner or stop the polling.
  const [flow, setFlow] = useState<AuthorizationFlow | null>(null);
  const [startingProviderId, setStartingProviderId] = useState<string | null>(null);
  const [pendingCode, setPendingCode] = useState<string | null>(null);
  const [disconnectRequest, setDisconnectRequest] = useState<DisconnectRequest | null>(null);
  const startControllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setError("");
    Promise.all([listProviders(controller.signal), listAccounts(controller.signal)])
      .then(([nextProviders, nextAccounts]) => {
        if (controller.signal.aborted) return;
        setProviders(nextProviders);
        setAccounts(nextAccounts);
      })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) setError(errorMessage(reason, t("externalAccounts.loadFailed")));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [revision, t]);

  // A start request must not outlive the page; leaving aborts it.
  useEffect(() => () => startControllerRef.current?.abort(), []);

  const refreshAccounts = useCallback(async () => {
    setAccounts(await listAccounts());
  }, []);

  const concludeFlow = useCallback((outcome: AuthorizationOutcome, message: string | null = null) => {
    setFlow(null);
    if (outcome === "COMPLETED") {
      toast.success(t("externalAccounts.authorized"));
      void refreshAccounts().catch((reason: unknown) => {
        toast.error(errorMessage(reason, t("externalAccounts.loadFailed")));
      });
      return;
    }
    if (outcome === "FAILED") {
      toast.error(t("externalAccounts.authorizationFailed", { message: message ?? "" }));
      return;
    }
    toast.warning(t("externalAccounts.authorizationExpired"));
  }, [refreshAccounts, t, toast]);

  // Poll the authorization session until it reaches a terminal state or expires.
  // Leaving the page or cancelling stops the polling only; the browser flow is untouched.
  useEffect(() => {
    if (!flow) return;
    const current = flow;
    const controller = new AbortController();
    let stopped = false;
    let timer: number | undefined;

    async function tick() {
      if (Date.now() >= current.expiresAt) {
        concludeFlow("EXPIRED");
        return;
      }
      let result;
      try {
        result = await getAuthorization(current.sessionId, controller.signal);
      } catch (reason) {
        if (stopped) return;
        if (isApiError(reason) && reason.status >= 400 && reason.status < 500) {
          concludeFlow("FAILED", reason.message);
          return;
        }
        // Transient failure: keep waiting until the session expires.
        timer = window.setTimeout(() => void tick(), AUTHORIZATION_POLL_INTERVAL_MS);
        return;
      }
      if (stopped) return;
      if (result.status === "PENDING") {
        timer = window.setTimeout(() => void tick(), AUTHORIZATION_POLL_INTERVAL_MS);
        return;
      }
      concludeFlow(result.status, result.errorMessage);
    }

    timer = window.setTimeout(() => void tick(), AUTHORIZATION_POLL_INTERVAL_MS);
    return () => {
      stopped = true;
      controller.abort();
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [flow, concludeFlow]);

  async function openInSystemBrowser(url: string) {
    // `openTargetPage` resolves with `opened: false` instead of rejecting when the
    // desktop shell cannot open the page; only an exception reaches the fallback.
    if (desktopBridge.isDesktop()) {
      try {
        const result = await desktopBridge.openTargetPage({ mode: "browser", url });
        if (result.opened) return;
      } catch {
        // Fall through to the browser popup.
      }
    }
    // `window.open(..., "noopener")` returns null even on success, so the opener
    // link is severed by hand to keep the blocked-popup detection meaningful.
    const popup = window.open(url, "_blank");
    if (popup) {
      popup.opener = null;
      return;
    }
    toast.warning(t("externalAccounts.popupBlocked"));
  }

  async function startFlow(provider: ExternalAccountProviderView, targetAccountCode: string | null = null) {
    if (flow || startingProviderId) return;
    const requestedScopes = requiredScopesOf(provider);
    const controller = new AbortController();
    startControllerRef.current = controller;
    setStartingProviderId(provider.providerId);
    try {
      const session = await startAuthorization({
        providerId: provider.providerId,
        requestedScopes: requestedScopes.length > 0 ? requestedScopes : undefined,
        targetAccountCode,
        signal: controller.signal,
      });
      if (controller.signal.aborted) return;
      setFlow({
        sessionId: session.sessionId,
        authorizeUrl: session.authorizeUrl,
        expiresAt: toEpochMs(session.expiresAt),
        providerId: provider.providerId,
      });
      void openInSystemBrowser(session.authorizeUrl);
    } catch (reason) {
      if (controller.signal.aborted) return;
      toast.error(errorMessage(reason, t("externalAccounts.startFailed")));
    } finally {
      if (startControllerRef.current === controller) startControllerRef.current = null;
      if (!controller.signal.aborted) setStartingProviderId(null);
    }
  }

  function cancelWaiting() {
    setFlow(null);
    toast.info(t("externalAccounts.authorizationCancelled"));
  }

  async function makeDefault(account: ExternalAccountView) {
    if (pendingCode) return;
    setPendingCode(account.accountCode);
    try {
      const updated = await setDefaultAccount(account.accountCode);
      setAccounts((current) => current.map((item) => {
        if (item.accountCode === updated.accountCode) return updated;
        return item.accountKind === updated.accountKind && item.isDefault ? { ...item, isDefault: false } : item;
      }));
      toast.success(t("externalAccounts.defaultUpdated"));
    } catch (reason) {
      toast.error(errorMessage(reason, t("externalAccounts.operationFailed")));
    } finally {
      setPendingCode(null);
    }
  }

  async function confirmDisconnect(force: boolean) {
    if (pendingCode) return;
    const request = disconnectRequest;
    const accountCode = request?.mode === "revoke"
      ? request.account.accountCode
      : request?.mode === "force"
        ? request.accountCode
        : null;
    if (!accountCode) return;
    setPendingCode(accountCode);
    try {
      const result = await disconnectAccount(accountCode, { force });
      if (result.disconnected) {
        setAccounts((current) => current.filter((item) => item.accountCode !== accountCode));
        toast.success(t(force ? "externalAccounts.forceDisconnected" : "externalAccounts.disconnected"));
      } else {
        toast.error(t("externalAccounts.operationFailed"));
      }
      setDisconnectRequest(null);
      await refreshAccounts();
    } catch (reason) {
      const revokeFailure = force ? null : readRevokeFailure(reason);
      if (revokeFailure?.forceAvailable) {
        // The provider refused to revoke its tokens. Keep the dialog open and
        // offer to drop the local account instead.
        const name = request?.mode === "revoke" ? accountLabel(request.account) : accountCode;
        setDisconnectRequest({ mode: "force", accountCode, name, reason: revokeFailure.reason });
        return;
      }
      setDisconnectRequest(null);
      toast.error(
        revokeFailure
          ? t("externalAccounts.forceUnavailable", { reason: revokeFailure.reason })
          : errorMessage(reason, t("externalAccounts.operationFailed")),
      );
    } finally {
      setPendingCode(null);
    }
  }

  const busy = Boolean(flow) || startingProviderId !== null || pendingCode !== null;
  const hasData = providers.length > 0 || accounts.length > 0;
  // Accounts are grouped by providerId: several providers may share one
  // accountKind, and each authorization must carry the owning provider.
  const accountsByProvider = useMemo(() => {
    const grouped = new Map<string, ExternalAccountView[]>();
    for (const account of accounts) {
      const group = grouped.get(account.providerId);
      if (group) group.push(account);
      else grouped.set(account.providerId, [account]);
    }
    return grouped;
  }, [accounts]);

  const disconnectLabel = disconnectRequest
    ? disconnectRequest.mode === "revoke" ? accountLabel(disconnectRequest.account) : disconnectRequest.name
    : "";
  const disconnectAccountCode = disconnectRequest?.mode === "revoke"
    ? disconnectRequest.account.accountCode
    : disconnectRequest?.mode === "force"
      ? disconnectRequest.accountCode
      : null;
  const forceDisconnecting = disconnectRequest?.mode === "force";

  return (
    <div data-theme-part="external-accounts-page" className="min-w-0 space-y-5">
      <PageHeader
        title={t("externalAccounts.title")}
        actions={
          <Button variant="outline" disabled={loading} onClick={() => setRevision((value) => value + 1)}>
            {loading && hasData ? <LoaderCircle className="animate-spin" size={16} aria-hidden="true" /> : null}
            {t("externalAccounts.refresh")}
          </Button>
        }
      />
      {flow ? (
        <AuthorizationWaitingBanner
          flow={flow}
          providerName={providers.find((provider) => provider.providerId === flow.providerId)?.displayName ?? ""}
          onCancel={cancelWaiting}
        />
      ) : null}
      {error ? (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-[var(--color-error)]">
          <span>{error}</span>
          <Button size="sm" variant="outline" onClick={() => setRevision((value) => value + 1)}>
            {t("externalAccounts.retry")}
          </Button>
        </p>
      ) : null}
      {loading && !hasData ? (
        <p role="status" className="flex items-center gap-2 text-sm text-[var(--color-on-surface-variant)]">
          <LoaderCircle className="animate-spin" size={16} aria-hidden="true" />
          {t("externalAccounts.loading")}
        </p>
      ) : null}
      {!loading && !error && providers.length === 0 ? (
        <section className="flex flex-col items-start gap-3 rounded-lg border border-dashed border-[var(--color-outline-variant)] p-6">
          <IdCard size={28} aria-hidden="true" className="text-[var(--color-on-surface-variant)]" />
          <div className="space-y-1">
            <h2 className="font-semibold">{t("externalAccounts.emptyTitle")}</h2>
            <p className="text-sm text-[var(--color-on-surface-variant)]">{t("externalAccounts.emptyDescription")}</p>
          </div>
          <Button variant="outline" nativeButton={false} render={<Link to={CAPABILITY_CENTER_PATH} />}>
            {t("externalAccounts.goToCapabilityCenter")}
          </Button>
        </section>
      ) : null}
      {providers.length > 0 ? (
        <div data-settings-section className="max-w-5xl divide-y divide-[var(--color-outline-variant)] rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)]">
          {providers.map((provider) => (
            <ProviderSection
              key={provider.providerId}
              provider={provider}
              accounts={accountsByProvider.get(provider.providerId) ?? []}
              busy={busy}
              starting={startingProviderId === provider.providerId}
              pendingCode={pendingCode}
              onConnect={() => void startFlow(provider)}
              onAuthorize={(account) => void startFlow(provider, account.accountCode)}
              onMakeDefault={(account) => void makeDefault(account)}
              onDisconnect={(account) => setDisconnectRequest({ mode: "revoke", account })}
            />
          ))}
        </div>
      ) : null}
      <ConfirmDialog
        open={disconnectRequest !== null}
        title={
          disconnectRequest?.mode === "force"
            ? t("externalAccounts.forceDisconnectTitle", { name: disconnectLabel })
            : disconnectRequest
              ? t("externalAccounts.disconnectTitle", { name: disconnectLabel })
              : ""
        }
        description={
          disconnectRequest?.mode === "force"
            ? `${t("externalAccounts.forceDisconnectReason", { reason: disconnectRequest.reason })} ${t("externalAccounts.forceDisconnectNotice")}`
            : t("externalAccounts.disconnectDescription")
        }
        confirmText={forceDisconnecting ? t("externalAccounts.forceDisconnect") : t("externalAccounts.disconnect")}
        cancelText={t("common:actions.cancel")}
        pendingText={forceDisconnecting ? t("externalAccounts.forceDisconnecting") : t("externalAccounts.disconnecting")}
        pending={disconnectAccountCode !== null && pendingCode === disconnectAccountCode}
        onCancel={() => setDisconnectRequest(null)}
        onConfirm={() => void confirmDisconnect(forceDisconnecting)}
      />
    </div>
  );
}

interface AuthorizationWaitingBannerProps {
  flow: AuthorizationFlow;
  providerName: string;
  onCancel: () => void;
}

function AuthorizationWaitingBanner({ flow, providerName, onCancel }: AuthorizationWaitingBannerProps) {
  const { t } = useTranslation("pages");
  return (
    <div role="status" className="flex flex-wrap items-center gap-3 rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-3 py-2 text-sm">
      <LoaderCircle className="animate-spin" size={16} aria-hidden="true" />
      <div className="min-w-0 flex-1 basis-60 space-y-1">
        <p>
          {providerName ? <span className="font-medium">{providerName} · </span> : null}
          {t("externalAccounts.waiting")}
        </p>
        <p className="break-all text-xs text-[var(--color-on-surface-variant)]">
          {t("externalAccounts.waitingHint")}{" "}
          <a href={flow.authorizeUrl} target="_blank" rel="noopener noreferrer" className="underline underline-offset-2">
            {flow.authorizeUrl}
          </a>
        </p>
      </div>
      <Button size="sm" variant="outline" onClick={onCancel}>
        {t("externalAccounts.cancelWait")}
      </Button>
    </div>
  );
}

interface ProviderSectionProps {
  provider: ExternalAccountProviderView;
  accounts: ExternalAccountView[];
  busy: boolean;
  /** Only the provider whose authorization request is in flight shows a spinner. */
  starting: boolean;
  pendingCode: string | null;
  onConnect: () => void;
  onAuthorize: (account: ExternalAccountView) => void;
  onMakeDefault: (account: ExternalAccountView) => void;
  onDisconnect: (account: ExternalAccountView) => void;
}

function ProviderSection({
  provider,
  accounts,
  busy,
  starting,
  pendingCode,
  onConnect,
  onAuthorize,
  onMakeDefault,
  onDisconnect,
}: ProviderSectionProps) {
  const { t } = useTranslation("pages");
  const headingId = useId();
  // An orphan provider (its pack is disabled or uninstalled) cannot start a new
  // authorization; its accounts can only be disconnected or made default.
  const orphan = isOrphanProvider(provider);
  const connectDisabled = orphan || !provider.engineReady || busy;
  const scopeLabel = useMemo(() => createScopeLabel(provider, t), [provider, t]);

  return (
    <section aria-labelledby={headingId} className="space-y-4 p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <h2 id={headingId} className="break-words font-semibold">{provider.displayName}</h2>
          <p className="text-sm text-[var(--color-on-surface-variant)]">
            {t("externalAccounts.providedBy", { packName: provider.packName })}
          </p>
        </div>
        {orphan ? null : (
          <Button disabled={connectDisabled} onClick={onConnect}>
            {starting ? <LoaderCircle className="animate-spin" size={16} aria-hidden="true" /> : null}
            {t("externalAccounts.connect")}
          </Button>
        )}
      </div>
      {orphan ? (
        <p className="flex flex-wrap items-center gap-2 text-sm text-[var(--color-on-surface-variant)]">
          <TriangleAlert size={16} aria-hidden="true" />
          <Badge variant="warning" className="h-auto max-w-full whitespace-normal text-left">
            {t("externalAccounts.orphanProvider")}
          </Badge>
        </p>
      ) : !provider.engineReady ? (
        <p className="flex flex-wrap items-center gap-2 text-sm text-[var(--color-on-surface-variant)]">
          <TriangleAlert size={16} aria-hidden="true" />
          <Badge variant="warning" className="h-auto max-w-full whitespace-normal text-left">
            {t("externalAccounts.engineMissing")}
          </Badge>
        </p>
      ) : null}
      {provider.requiredByPacks.length > 0 ? (
        <div className="space-y-1.5">
          <p className="text-xs font-medium text-[var(--color-on-surface-variant)]">{t("externalAccounts.requiredByPacks")}</p>
          <ul className="flex flex-wrap gap-1.5" aria-label={t("externalAccounts.requiredByPacks")}>
            {provider.requiredByPacks.map((pack) => (
              <li key={pack.packId}>
                <Badge variant={pack.required ? "secondary" : "outline"}>
                  {pack.packName}
                  {pack.required ? ` · ${t("externalAccounts.required")}` : ""}
                </Badge>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {accounts.length === 0 ? (
        <p className="text-sm text-[var(--color-on-surface-variant)]">{t("externalAccounts.noAccounts")}</p>
      ) : (
        <ul className="divide-y divide-[var(--color-outline-variant)]">
          {accounts.map((account) => {
            const missing = missingScopesOf(provider, account);
            const needsAuthorization = account.status !== "CONNECTED" || missing.length > 0;
            const accountPending = pendingCode === account.accountCode;
            const label = accountLabel(account);
            return (
              <li key={account.accountCode} className="space-y-3 py-4 first:pt-0 last:pb-0">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1 basis-60 space-y-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="break-all font-medium">{label}</span>
                      <Badge variant={statusVariant(account.status)}>{t(`externalAccounts.status.${account.status}`)}</Badge>
                      {account.isDefault ? <Badge variant="info">{t("externalAccounts.isDefault")}</Badge> : null}
                    </div>
                    {account.grantedScopes.length > 0 ? (
                      <div className="flex flex-wrap items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]">
                        <span>{t("externalAccounts.grantedScopes")}</span>
                        {account.grantedScopes.map((scope, index) => <Badge key={`${scope}-${index}`} variant="outline">{scopeLabel(scope)}</Badge>)}
                      </div>
                    ) : null}
                    {missing.length > 0 ? (
                      <p className="text-xs text-[var(--color-warning)]">
                        {t("externalAccounts.missingScopes", { scopes: missing.map(scopeLabel).join(", ") })}
                      </p>
                    ) : null}
                    {account.usedByPacks.length > 0 ? (
                      <div className="flex flex-wrap items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]">
                        <span>{t("externalAccounts.usedByPacks")}</span>
                        {account.usedByPacks.map((pack) => <Badge key={pack.packId} variant="secondary">{pack.packName}</Badge>)}
                      </div>
                    ) : null}
                    {account.lastError ? (
                      <p className="break-words text-xs text-[var(--color-error)]">
                        {t("externalAccounts.lastError")}: {account.lastError}
                      </p>
                    ) : null}
                  </div>
                  <div
                    role="group"
                    aria-label={t("externalAccounts.accountActions", { name: label })}
                    className="flex shrink-0 flex-wrap items-center gap-1"
                  >
                    {!account.isDefault ? (
                      <Button size="sm" variant="outline" disabled={Boolean(pendingCode)} onClick={() => onMakeDefault(account)}>
                        {t("externalAccounts.setDefault")}
                      </Button>
                    ) : null}
                    {orphan ? null : (
                      <Button
                        size="sm"
                        variant={needsAuthorization ? "default" : "outline"}
                        disabled={connectDisabled}
                        onClick={() => onAuthorize(account)}
                      >
                        {account.status === "CONNECTED" ? t("externalAccounts.grantAccess") : t("externalAccounts.reauthorize")}
                      </Button>
                    )}
                    <Button
                      size="sm"
                      variant="ghost"
                      className="text-destructive hover:text-destructive"
                      disabled={Boolean(pendingCode)}
                      aria-busy={accountPending}
                      onClick={() => onDisconnect(account)}
                    >
                      {t("externalAccounts.disconnect")}
                    </Button>
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
