import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { Link } from "react-router";
import { useTranslation } from "react-i18next";
import { Copy, IdCard, LoaderCircle, Lock } from "lucide-react";

import { ConfirmDialog } from "@/components/confirm-dialog";
import { InfoTooltip } from "@/components/info-tooltip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useToast } from "@/components/ui/toast";
import { PageHeader } from "@/shared";
import { isApiError } from "@/shared/api/httpClient";
import { DesktopBridge } from "@/shared/desktop/DesktopBridge";
import {
  clearProviderCredentials,
  disconnect as disconnectAccount,
  getAuthorization,
  isOrphanProvider,
  listAccounts,
  listProviders,
  readRevokeFailure,
  saveProviderCredentials,
  setDefault as setDefaultAccount,
  startAuthorization,
  type ExternalAccountProviderView,
  type ExternalAccountView,
} from "../api/externalAccountApi";
import { scopeDisplayDescription, scopeDisplayName } from "../model/scopeDescription";

/** Poll interval while waiting for the browser authorization to finish. */
const AUTHORIZATION_POLL_INTERVAL_MS = 1500;

const CAPABILITY_CENTER_PATH = "/settings/capability-packs?category=platform%20services";

type AuthorizationOutcome = "COMPLETED" | "FAILED" | "EXPIRED";

interface AuthorizationFlow {
  sessionId: string;
  authorizeUrl: string;
  expiresAt: number;
  providerId: string;
}

interface StartAuthorizationResult {
  ok: boolean;
  message?: string;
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

  async function startFlow(
    provider: ExternalAccountProviderView,
    targetAccountCode: string | null = null,
  ): Promise<StartAuthorizationResult> {
    if (flow || startingProviderId) {
      return { ok: false, message: t("externalAccounts.startFailed") };
    }
    // One authorization covers the provider's whole declared catalog: request
    // every scope instead of only the subset aggregated from capability packs.
    const requestedScopes = [...new Set(provider.scopes.map((scope) => scope.id))];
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
      if (controller.signal.aborted) {
        return { ok: false, message: t("externalAccounts.startFailed") };
      }
      setFlow({
        sessionId: session.sessionId,
        authorizeUrl: session.authorizeUrl,
        expiresAt: toEpochMs(session.expiresAt),
        providerId: provider.providerId,
      });
      void openInSystemBrowser(session.authorizeUrl);
      return { ok: true };
    } catch (reason) {
      if (controller.signal.aborted) {
        return { ok: false, message: t("externalAccounts.startFailed") };
      }
      const message = errorMessage(reason, t("externalAccounts.startFailed"));
      toast.error(message);
      return { ok: false, message };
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

  const replaceProvider = useCallback((updated: ExternalAccountProviderView) => {
    setProviders((current) =>
      current.map((item) => (item.providerId === updated.providerId ? updated : item)),
    );
  }, []);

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
        <div className="flex max-w-5xl flex-col gap-4">
          {providers.map((provider) => (
            <ProviderCard
              key={provider.providerId}
              provider={provider}
              accounts={accountsByProvider.get(provider.providerId) ?? []}
              busy={busy}
              starting={startingProviderId === provider.providerId}
              pendingCode={pendingCode}
              onStartAuthorization={startFlow}
              onMakeDefault={(account) => void makeDefault(account)}
              onDisconnect={(account) => setDisconnectRequest({ mode: "revoke", account })}
              onProviderUpdated={replaceProvider}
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

interface ProviderCardProps {
  provider: ExternalAccountProviderView;
  accounts: ExternalAccountView[];
  busy: boolean;
  /** Only the provider whose authorization request is in flight shows a spinner. */
  starting: boolean;
  pendingCode: string | null;
  onStartAuthorization: (
    provider: ExternalAccountProviderView,
    targetAccountCode?: string | null,
  ) => Promise<StartAuthorizationResult>;
  onMakeDefault: (account: ExternalAccountView) => void;
  onDisconnect: (account: ExternalAccountView) => void;
  onProviderUpdated: (provider: ExternalAccountProviderView) => void;
}

function ProviderCard({
  provider,
  accounts,
  busy: interactionBusy,
  starting,
  pendingCode,
  onStartAuthorization,
  onMakeDefault,
  onDisconnect,
  onProviderUpdated,
}: ProviderCardProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const headingId = useId();
  const credentialsPanelId = useId();
  const redirectId = useId();
  const clientIdInputId = useId();
  const clientSecretInputId = useId();
  const [scopesOpen, setScopesOpen] = useState(false);
  const [credentialsExpanded, setCredentialsExpanded] = useState(false);
  const [clientId, setClientId] = useState(provider.clientId ?? "");
  const [clientSecret, setClientSecret] = useState("");
  const [saving, setSaving] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [formError, setFormError] = useState("");

  useEffect(() => {
    setClientId(provider.clientId ?? "");
  }, [provider.clientId]);

  // An orphan provider (its pack is disabled or uninstalled) cannot start a new
  // authorization; its accounts can only be disconnected or made default.
  const orphan = isOrphanProvider(provider);
  const managed = provider.clientCredentialsSource === "managed";
  const credentialsReady = provider.clientCredentialsConfigured;
  const credentialsFormVisible = !orphan && !managed && (!credentialsReady || credentialsExpanded);
  const operationsBusy = interactionBusy || saving || clearing;
  const connectDisabled = orphan || !provider.engineReady || !credentialsReady || operationsBusy;
  const hasVaultEntry = provider.clientCredentialsSource === "hostVault";
  const secretMissing =
    provider.clientSecretRequired
    && !provider.hasClientSecret
    && !clientSecret.trim();

  // Healthy, fully configured providers stay label-free: only exception or
  // setup states surface a provider-level badge, and they are mutually exclusive.
  const providerStatus = orphan
    ? { label: t("externalAccounts.orphanProvider"), variant: "warning" as const, wrap: true }
    : !provider.engineReady
      ? { label: t("externalAccounts.engineMissing"), variant: "warning" as const, wrap: true }
      : !managed && !credentialsReady
        ? { label: t("externalAccounts.oauthClient.statusRequired"), variant: "warning" as const, wrap: false }
        : null;

  async function copyRedirectUri() {
    if (!provider.redirectUri) return;
    try {
      await navigator.clipboard.writeText(provider.redirectUri);
      toast.success(t("externalAccounts.oauthClient.redirectCopied"));
    } catch {
      toast.warning(t("externalAccounts.oauthClient.redirectCopyFailed"));
    }
  }

  function validateCredentials() {
    if (!clientId.trim()) {
      setFormError(t("externalAccounts.oauthClient.clientIdRequired"));
      return false;
    }
    if (secretMissing) {
      setFormError(t("externalAccounts.oauthClient.clientSecretRequiredError"));
      return false;
    }
    return true;
  }

  function saveCredentials() {
    return saveProviderCredentials(provider.providerId, {
      clientId: clientId.trim(),
      clientSecret: clientSecret.trim() || undefined,
    });
  }

  /** Save credentials from the configured form without starting authorization. */
  async function handleSave() {
    if (operationsBusy || !validateCredentials()) return;
    setSaving(true);
    setFormError("");
    try {
      const updated = await saveCredentials();
      setClientSecret("");
      onProviderUpdated(updated);
      setCredentialsExpanded(false);
      toast.success(t("externalAccounts.oauthClient.saved"));
    } catch (reason) {
      setFormError(errorMessage(reason, t("externalAccounts.oauthClient.saveFailed")));
    } finally {
      setSaving(false);
    }
  }

  /**
   * The single primary action while credentials are missing: persist the
   * credentials, then immediately request the provider's full scope catalog.
   */
  async function handleSaveAndConnect() {
    if (operationsBusy || !validateCredentials()) return;
    setSaving(true);
    setFormError("");
    let updated: ExternalAccountProviderView;
    try {
      updated = await saveCredentials();
    } catch (reason) {
      setFormError(errorMessage(reason, t("externalAccounts.oauthClient.saveFailed")));
      setSaving(false);
      return;
    }
    setClientSecret("");
    setSaving(false);
    // Reflect the saved credentials in the parent list before starting the
    // browser authorization so the card switches to the configured layout.
    onProviderUpdated(updated);
    toast.success(t("externalAccounts.oauthClient.saved"));
    const result = await onStartAuthorization(updated);
    if (!result.ok) {
      // The credentials are safely stored; keep the form open so a failed
      // authorization start is not reduced to a transient toast.
      setCredentialsExpanded(true);
      setFormError(
        t("externalAccounts.oauthClient.saveAndConnectStartFailed", {
          message: result.message ?? t("externalAccounts.startFailed"),
        }),
      );
    }
  }

  async function handleClear() {
    if (operationsBusy || !hasVaultEntry) return;
    setClearing(true);
    setFormError("");
    try {
      const updated = await clearProviderCredentials(provider.providerId);
      setClientId(updated.clientId ?? "");
      setClientSecret("");
      onProviderUpdated(updated);
      setCredentialsExpanded(false);
      toast.success(t("externalAccounts.oauthClient.cleared"));
    } catch (reason) {
      setFormError(errorMessage(reason, t("externalAccounts.oauthClient.clearFailed")));
    } finally {
      setClearing(false);
    }
  }

  function toggleCredentials() {
    setFormError("");
    setCredentialsExpanded((value) => !value);
  }

  return (
    <>
      <Card
        data-settings-card
        data-theme-part="external-account-provider-card"
        className="min-w-0 gap-0 p-5"
      >
        <section aria-labelledby={headingId} className="space-y-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="flex min-w-0 flex-1 basis-60 flex-wrap items-center gap-x-2 gap-y-1.5">
              <h2 id={headingId} className="break-words font-semibold">{provider.displayName}</h2>
              <InfoTooltip ariaLabel={t("externalAccounts.providedBy", { packName: provider.packName })}>
                <div className="space-y-2">
                  <p>{t("externalAccounts.providedBy", { packName: provider.packName })}</p>
                  <p>{t("externalAccounts.oauthClient.description")}</p>
                </div>
              </InfoTooltip>
              {providerStatus ? (
                <Badge
                  variant={providerStatus.variant}
                  className={providerStatus.wrap ? "h-auto max-w-full whitespace-normal text-left" : undefined}
                >
                  {providerStatus.label}
                </Badge>
              ) : null}
            </div>
            <div className="ml-auto flex shrink-0 flex-wrap items-center gap-2">
              <Button
                type="button"
                size="sm"
                variant="outline"
                aria-haspopup="dialog"
                aria-expanded={scopesOpen}
                onClick={() => setScopesOpen(true)}
              >
                {t("externalAccounts.scopesDialog.open", { count: provider.scopes.length })}
              </Button>
              {orphan ? null : (
                <>
                  {!managed && credentialsReady ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      aria-expanded={credentialsExpanded}
                      aria-controls={credentialsFormVisible ? credentialsPanelId : undefined}
                      onClick={toggleCredentials}
                    >
                      {t("externalAccounts.oauthClient.configure")}
                    </Button>
                  ) : null}
                  {credentialsReady ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={connectDisabled}
                      onClick={() => void onStartAuthorization(provider)}
                    >
                      {starting ? <LoaderCircle className="animate-spin" size={16} aria-hidden="true" /> : null}
                      {accounts.length > 0 ? t("externalAccounts.addAccount") : t("externalAccounts.connect")}
                    </Button>
                  ) : null}
                </>
              )}
            </div>
          </div>

          {credentialsFormVisible ? (
            <div
              id={credentialsPanelId}
              className="space-y-3 border-t border-[var(--color-outline-variant)] pt-4"
            >
              {provider.clientCredentialsSource === "environment" ? (
                <p role="status" className="text-xs text-[var(--color-on-surface-variant)]">
                  {t("externalAccounts.oauthClient.envNotice")}
                </p>
              ) : null}
              {provider.redirectUri ? (
                <div className="space-y-1.5">
                  <div className="flex items-center gap-2">
                    <Label htmlFor={redirectId} className="text-xs font-medium">
                      {t("externalAccounts.oauthClient.redirectUri")}
                    </Label>
                    <Badge variant="outline" className="gap-1 px-1.5 py-0 text-[10px] font-normal text-[var(--color-on-surface-variant)]">
                      <Lock size={10} aria-hidden="true" />
                      {t("externalAccounts.oauthClient.readOnly")}
                    </Badge>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <Input
                      id={redirectId}
                      readOnly
                      aria-readonly="true"
                      value={provider.redirectUri}
                      className="min-w-0 flex-1 cursor-default select-all border-dashed bg-[var(--color-surface-container-highest)]/50 font-mono text-xs text-[var(--color-on-surface-variant)] focus-visible:border-[var(--color-outline-variant)] focus-visible:ring-0"
                    />
                    <Button type="button" size="sm" variant="outline" onClick={() => void copyRedirectUri()}>
                      <Copy size={14} aria-hidden="true" />
                      {t("externalAccounts.oauthClient.copy")}
                    </Button>
                  </div>
                </div>
              ) : null}
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="space-y-1.5">
                  <Label htmlFor={clientIdInputId} className="text-xs font-medium">
                    {t("externalAccounts.oauthClient.clientId")}
                  </Label>
                  <Input
                    id={clientIdInputId}
                    value={clientId}
                    disabled={operationsBusy}
                    autoComplete="off"
                    spellCheck={false}
                    placeholder={t("externalAccounts.oauthClient.clientIdPlaceholder")}
                    onChange={(event) => {
                      setClientId(event.target.value);
                      setFormError("");
                    }}
                  />
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor={clientSecretInputId} className="text-xs font-medium">
                    {t(
                      provider.clientSecretRequired
                        ? "externalAccounts.oauthClient.clientSecretRequired"
                        : "externalAccounts.oauthClient.clientSecretOptional",
                    )}
                  </Label>
                  <Input
                    id={clientSecretInputId}
                    type="password"
                    value={clientSecret}
                    disabled={operationsBusy}
                    autoComplete="new-password"
                    placeholder={t(
                      provider.hasClientSecret
                        ? "externalAccounts.oauthClient.clientSecretConfiguredPlaceholder"
                        : "externalAccounts.oauthClient.clientSecretPlaceholder",
                    )}
                    onChange={(event) => {
                      setClientSecret(event.target.value);
                      setFormError("");
                    }}
                  />
                </div>
              </div>
              {formError ? (
                <p role="alert" className="text-xs text-[var(--color-error)]">{formError}</p>
              ) : null}
              <div className="flex flex-wrap items-center gap-2">
                {credentialsReady ? (
                  <>
                    <Button type="button" size="sm" disabled={operationsBusy} onClick={() => void handleSave()}>
                      {saving ? <LoaderCircle className="animate-spin" size={14} aria-hidden="true" /> : null}
                      {t("externalAccounts.oauthClient.save")}
                    </Button>
                    {hasVaultEntry ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={operationsBusy}
                        className="text-destructive hover:text-destructive"
                        onClick={() => void handleClear()}
                      >
                        {clearing ? <LoaderCircle className="animate-spin" size={14} aria-hidden="true" /> : null}
                        {t("externalAccounts.oauthClient.clear")}
                      </Button>
                    ) : null}
                  </>
                ) : (
                  <Button
                    type="button"
                    disabled={operationsBusy || !provider.engineReady}
                    onClick={() => void handleSaveAndConnect()}
                  >
                    {saving ? <LoaderCircle className="animate-spin" size={16} aria-hidden="true" /> : null}
                    {t("externalAccounts.oauthClient.saveAndConnect")}
                  </Button>
                )}
              </div>
            </div>
          ) : null}

          {accounts.length > 0 ? (
            <ul className="divide-y divide-[var(--color-outline-variant)] border-t border-[var(--color-outline-variant)]">
              {accounts.map((account) => {
                const missing = missingScopesOf(provider, account);
                const needsAuthorization = account.status !== "CONNECTED" || missing.length > 0;
                const accountPending = pendingCode === account.accountCode;
                const label = accountLabel(account);
                const authorizeLabel = account.status === "CONNECTED" && missing.length > 0
                  ? t("externalAccounts.grantAccess")
                  : t("externalAccounts.reauthorize");
                return (
                  <li key={account.accountCode} className="space-y-2 py-3 last:pb-0">
                    <div className="flex flex-wrap items-start justify-between gap-3">
                      <div className="min-w-0 flex-1 basis-60 space-y-1.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="break-all font-medium">{label}</span>
                          {account.status !== "CONNECTED" ? (
                            <Badge variant={statusVariant(account.status)}>{t(`externalAccounts.status.${account.status}`)}</Badge>
                          ) : null}
                          {accounts.length > 1 && account.isDefault ? (
                            <Badge variant="info">{t("externalAccounts.isDefault")}</Badge>
                          ) : null}
                        </div>
                        {missing.length > 0 ? (
                          <p className="text-xs text-[var(--color-warning)]">{t("externalAccounts.missingPermissions")}</p>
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
                            onClick={() => void onStartAuthorization(provider, account.accountCode)}
                          >
                            {authorizeLabel}
                          </Button>
                        )}
                        <Button
                          size="sm"
                          variant="outline"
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
          ) : null}
        </section>
      </Card>
      <ScopesDialog
        open={scopesOpen}
        onOpenChange={setScopesOpen}
        provider={provider}
        accounts={accounts}
      />
    </>
  );
}

interface ScopesDialogProps {
  provider: ExternalAccountProviderView;
  accounts: ExternalAccountView[];
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Full declared scope catalog for one provider, plus the current authorization
 * state of every connected account. The trigger button shows the scope count so
 * the information stays available without adding a tag wall to the card.
 */
function ScopesDialog({ provider, accounts, open, onOpenChange }: ScopesDialogProps) {
  const { t } = useTranslation("pages");
  const accountsHeadingId = useId();
  const title = t("externalAccounts.scopesDialog.title", { name: provider.displayName });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[85dvh] flex-col sm:max-w-2xl">
        <DialogHeader className="shrink-0 pr-8">
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{t("externalAccounts.scopesDialog.description")}</DialogDescription>
        </DialogHeader>
        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto pr-1">
          {provider.scopes.length === 0 ? (
            <p className="text-sm text-[var(--color-on-surface-variant)]">
              {t("externalAccounts.scopesDialog.empty")}
            </p>
          ) : (
            <ul
              aria-label={title}
              className="divide-y divide-[var(--color-outline-variant)] overflow-hidden rounded-md border border-[var(--color-outline-variant)]"
            >
              {provider.scopes.map((scope) => {
                const description = scopeDisplayDescription(t, scope);
                return (
                  <li key={scope.id} className="space-y-1 px-3 py-2.5">
                    <p className="break-words text-sm font-medium text-[var(--color-on-surface)]">
                      {scopeDisplayName(t, scope)}
                    </p>
                    {description ? (
                      <p className="break-words text-xs leading-5 text-[var(--color-on-surface-variant)]">
                        {description}
                      </p>
                    ) : null}
                    <code className="block break-all font-mono text-[11px] leading-4 text-[var(--color-on-surface-variant)]">
                      {scope.id}
                    </code>
                  </li>
                );
              })}
            </ul>
          )}
          <section aria-labelledby={accountsHeadingId} className="space-y-2">
            <h3 id={accountsHeadingId} className="text-sm font-medium text-[var(--color-on-surface)]">
              {t("externalAccounts.scopesDialog.accountStatus")}
            </h3>
            {accounts.length === 0 ? (
              <p className="text-xs text-[var(--color-on-surface-variant)]">
                {t("externalAccounts.scopesDialog.noAccounts")}
              </p>
            ) : (
              <ul className="space-y-2">
                {accounts.map((account) => {
                  const granted = new Set(account.grantedScopes);
                  const missing = provider.scopes.filter((scope) => !granted.has(scope.id));
                  const grantedCount = provider.scopes.length - missing.length;
                  return (
                    <li
                      key={account.accountCode}
                      className="rounded-md border border-[var(--color-outline-variant)] px-3 py-2.5"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="break-all text-sm font-medium">{accountLabel(account)}</span>
                        {account.status !== "CONNECTED" ? (
                          <Badge variant={statusVariant(account.status)}>
                            {t(`externalAccounts.status.${account.status}`)}
                          </Badge>
                        ) : null}
                        {accounts.length > 1 && account.isDefault ? (
                          <Badge variant="info">{t("externalAccounts.isDefault")}</Badge>
                        ) : null}
                      </div>
                      <p className={`mt-1 text-xs ${missing.length > 0 ? "text-[var(--color-warning)]" : "text-[var(--color-on-surface-variant)]"}`}>
                        {t("externalAccounts.scopesDialog.accountGranted", {
                          granted: grantedCount,
                          total: provider.scopes.length,
                        })}
                      </p>
                      {missing.length > 0 ? (
                        <p className="mt-1 break-words text-xs text-[var(--color-warning)]">
                          {t("externalAccounts.missingScopes", {
                            scopes: missing.map((scope) => scopeDisplayName(t, scope)).join(", "),
                          })}
                        </p>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        </div>
        <DialogFooter className="shrink-0">
          <DialogClose render={<Button type="button" variant="outline" />}>
            {t("common:actions.close")}
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
