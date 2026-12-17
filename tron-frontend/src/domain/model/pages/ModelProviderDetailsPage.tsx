import { PersonAiBenefits } from "../components/PersonAiBenefits";
import { useCallback, useEffect, useRef, useState } from "react";

import { useTranslation } from "react-i18next";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import { notifyModelProvidersUpdated } from "@/shared/lib/shellEvents";
import { fetchModelReadiness } from "@/domain/model/api/modelApi";
import { isApiError } from "@/shared/api/httpClient";

import { ConfirmDialog } from "@/components/confirm-dialog";
import { InfoTooltip } from "@/components/info-tooltip";
import { Button } from "@/components/ui/button";

import { useToast } from "@/components/ui/toast";
import { SurfaceCard, useLocaleFormatters } from "@/shared";
import { ProviderPageHeader } from "@/domain/model/components/ProviderPageHeader";
import {
  createModelProviderAuthorization,
  disconnectModelProvider,
  fetchProviderAccountBalance,
  fetchModelProviderAuthorization,
  fetchModelProviderConnection,
  fetchModelProviderConnections,
  pollModelProviderAuthorization,
  syncModelProvider,
  type ModelProviderConnection,
  type ProviderAccountBalance,
  type ProviderAuthorizationSession,
} from "@/domain/model/api";

import { ConfiguredProviderPage } from "./ConfiguredProviderPage";

type AuthorizationPollOutcome = "completed" | "pending" | "error";

function detailPath(providerCode: string, authorizationSessionId?: string) {
  const query = new URLSearchParams({ providerCode });
  if (authorizationSessionId) query.set("authorizationSessionId", authorizationSessionId);
  return `/settings/model-providers/detail?${query.toString()}`;
}

function DetailLabel({
  help,
  helpAriaLabel,
  label,
}: {
  help: string;
  helpAriaLabel: string;
  label: string;
}) {
  return (
    <dt className="flex items-center gap-1.5 text-[13px] text-[var(--color-on-surface-variant)]">
      <span>{label}</span>
      <InfoTooltip ariaLabel={helpAriaLabel}>{help}</InfoTooltip>
    </dt>
  );
}

export function ModelProviderDetailsPage() {
  const [params] = useSearchParams();
  const providerCode = params.get("providerCode") ?? "";
  const { t } = useTranslation("pages");
  const [provider, setProvider] = useState<ModelProviderConnection | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    const controller = new AbortController();
    setProvider(null); setError(""); setLoading(true);
    fetchModelProviderConnections(controller.signal).then((records) => {
      const record = records.find((item) => item.providerCode === providerCode);
      if (!controller.signal.aborted) record ? setProvider(record) : setError(t("configuredProviders.errors.load"));
    }).catch((reason: unknown) => {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : t("configuredProviders.errors.load"));
    }).finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [providerCode, t]);
  if (loading) return <p role="status">{t("configuredProviders.loading")}</p>;
  if (error || !provider) return <p role="alert">{error || t("configuredProviders.errors.load")}</p>;
  return provider.source === "Custom"
    ? <ConfiguredProviderPage key={providerCode} providerId={providerCode} />
    : <ManagedProviderDetailsPage key={providerCode} providerCode={providerCode} displayName={provider.displayName} />;
}

function ManagedProviderDetailsPage({ providerCode, displayName }: { providerCode: string; displayName: string }) {
  const navigate = useNavigate();
  const location = useLocation();
  const [searchParams] = useSearchParams();
  const toast = useToast();
  const { t } = useTranslation("pages");
  const { formatDateTime, formatNumber } = useLocaleFormatters();
  const authorizationSessionId = searchParams.get("authorizationSessionId");
  const [authorization, setAuthorization] =
    useState<ProviderAuthorizationSession | null>(null);
  const [connection, setConnection] = useState<ModelProviderConnection | null>(
    null,
  );
  const [accountBalance, setAccountBalance] =
    useState<ProviderAccountBalance | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<
    "authorize" | "sync" | "disconnect" | ""
  >("");
  const [checkingAuthorization, setCheckingAuthorization] = useState(false);
  const [disconnectOpen, setDisconnectOpen] = useState(false);
  const authorizationSessionRef = useRef<string | null>(null);
  const pollInFlightRef = useRef<Promise<AuthorizationPollOutcome> | null>(null);
  const authorizationErrorSessionRef = useRef<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const nextConnection = await fetchModelProviderConnection(providerCode);
      setConnection(nextConnection);
      if (
        nextConnection.status === "Connected" ||
        nextConnection.status === "Degraded"
      ) {
        try {
          setAccountBalance(
            await fetchProviderAccountBalance(providerCode),
          );
        } catch {
          setAccountBalance(null);
        }
      } else {
        setAccountBalance(null);
      }
    } catch (error) {
      toast.error(
        error instanceof Error
          ? error.message
          : t("modelProviders.messages.loadConnectionFailed"),
      );
    } finally {
      setLoading(false);
    }
  }, [t, toast, providerCode]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    authorizationSessionRef.current = authorization?.sessionId ?? null;
  }, [authorization?.sessionId]);

  useEffect(() => {
    if (!authorizationSessionId) {
      setAuthorization(null);
      return;
    }
    let active = true;
    void fetchModelProviderAuthorization(
      providerCode,
      authorizationSessionId,
    )
      .then((session) => {
        if (active) setAuthorization(session);
      })
      .catch((error) => {
        if (active) {
          toast.error(
            error instanceof Error
              ? error.message
              : t("modelProviders.messages.loadAuthorizationFailed"),
          );
        }
      });
    return () => {
      active = false;
    };
  }, [authorizationSessionId, t, toast, providerCode]);

  const clearAuthorization = useCallback(() => {
    authorizationSessionRef.current = null;
    setAuthorization(null);
    navigate(detailPath(providerCode), { replace: true, state: location.state });
  }, [location.state, navigate, providerCode]);

  const returnToOriginIfReady = useCallback(async () => {
    const setupState = location.state as { from?: string; fromSetupGuide?: boolean } | null;
    if (!setupState?.fromSetupGuide) return false;
    const summary = await fetchModelReadiness().catch(() => null);
    if (!summary?.chatReady) return false;
    navigate(setupState.from || "/workspace", { replace: true });
    return true;
  }, [location.state, navigate]);

  async function beginAuthorization() {
    setBusy("authorize");
    try {
      const session =
        await createModelProviderAuthorization(providerCode);
      authorizationSessionRef.current = session.sessionId;
      authorizationErrorSessionRef.current = null;
      setAuthorization(session);
      navigate(detailPath(providerCode, session.sessionId), { replace: true, state: location.state });
      window.open(session.loginUrl, "_blank", "noopener,noreferrer");
      toast.info(t("modelProviders.messages.authorizationPageOpened"));
      await load();
    } catch (error) {
      toast.error(
        error instanceof Error
          ? error.message
          : t("modelProviders.messages.openAuthorizationFailed"),
      );
    } finally {
      setBusy("");
    }
  }

  const pollAuthorization = useCallback(
    async (sessionId: string, showPending = true): Promise<AuthorizationPollOutcome> => {
      const inFlight = pollInFlightRef.current;
      let outcome: AuthorizationPollOutcome;
      if (inFlight) {
        outcome = await inFlight;
      } else {
        const task = (async (): Promise<AuthorizationPollOutcome> => {
          try {
            const result = await pollModelProviderAuthorization(
              providerCode,
              sessionId,
            );
            if (result.completed) {
              if (authorizationSessionRef.current !== sessionId) return "completed";
              authorizationErrorSessionRef.current = null;
              notifyModelProvidersUpdated();
              toast.success(t("modelProviders.messages.authorizationCompleted"));
              if (result.connection) setConnection(result.connection);
              if (await returnToOriginIfReady()) return "completed";
              clearAuthorization();
              await load();
              return "completed";
            }
            if (authorizationSessionRef.current === sessionId) {
              setAuthorization((current) =>
                current?.sessionId === sessionId
                  ? { ...current, ...result.session }
                  : current,
              );
            }
            authorizationErrorSessionRef.current = null;
            return "pending";
          } catch (error) {
            const message =
              error instanceof Error
                ? error.message
                : t("modelProviders.messages.pollAuthorizationFailed");
            if (showPending || authorizationErrorSessionRef.current !== sessionId) {
              authorizationErrorSessionRef.current = sessionId;
              toast.error(message);
            }
            if (
              isApiError(error) &&
              (error.code === "MODEL_PROVIDER_AUTH_ENDED" ||
                error.code === "MODEL_PROVIDER_AUTH_SESSION_NOT_FOUND") &&
              authorizationSessionRef.current === sessionId
            ) {
              clearAuthorization();
            }
            return "error";
          }
        })();
        pollInFlightRef.current = task;
        try {
          outcome = await task;
        } finally {
          if (pollInFlightRef.current === task) pollInFlightRef.current = null;
        }
      }
      if (showPending && outcome === "pending") {
        toast.info(t("modelProviders.messages.authorizationPending"));
      }
      return outcome;
    },
    [clearAuthorization, load, providerCode, returnToOriginIfReady, t, toast],
  );

  useEffect(() => {
    const sessionId = authorization?.sessionId;
    if (!sessionId) return;
    const check = () => {
      void pollAuthorization(sessionId, false);
    };
    check();
    const timer = window.setInterval(check, 2_000);
    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") check();
    };
    window.addEventListener("focus", onVisibilityChange);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", onVisibilityChange);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [authorization?.sessionId, pollAuthorization]);

  async function checkAuthorization() {
    if (!authorization) return;
    setCheckingAuthorization(true);
    try {
      await pollAuthorization(authorization.sessionId, true);
    } finally {
      setCheckingAuthorization(false);
    }
  }

  async function syncNow() {
    setBusy("sync");
    try {
      const run = await syncModelProvider(providerCode);
      notifyModelProvidersUpdated();
      toast.success(
        t("modelProviders.messages.syncCompleted", {
          count: run.modelCount ?? 0,
        }),
      );
      if (await returnToOriginIfReady()) return;
      await load();
    } catch (error) {
      toast.error(
        error instanceof Error
          ? error.message
          : t("modelProviders.messages.syncFailed"),
      );
      await load();
    } finally {
      setBusy("");
    }
  }

  async function disconnect() {
    setBusy("disconnect");
    try {
      await disconnectModelProvider(providerCode);
      notifyModelProvidersUpdated();
      clearAuthorization();
      setDisconnectOpen(false);
      toast.success(t("modelProviders.messages.disconnected"));
      await load();
    } catch (error) {
      toast.error(
        error instanceof Error
          ? error.message
          : t("modelProviders.messages.disconnectFailed"),
      );
    } finally {
      setBusy("");
    }
  }

  const connectionReady =
    connection?.status === "Connected" || connection?.status === "Degraded";

  return (
    <>
      <ProviderPageHeader
        title={t("configuredProviders.editTitle")}
        actions={
          <>
            <Button
              variant="secondary"
              onClick={() =>
                navigate(
                  `/settings/model-providers/catalog?providerCode=${providerCode}`,
                )
              }
            >

              {t("modelProviders.actions.remoteModels")}
            </Button>
            <Button
              variant="secondary"
              onClick={() =>
                navigate(
                  `/settings/model-providers/sync-runs?providerCode=${providerCode}`,
                )
              }
            >

              {t("modelProviders.actions.syncHistory")}
            </Button>
            <Button
              disabled={loading || Boolean(busy)}
              variant="secondary"
              onClick={() => void load()}
            >

              {t("modelProviders.actions.refresh")}
            </Button>
          </>
        }
      />

      <SurfaceCard className="mb-4 space-y-5">
        <h1 className="text-base font-semibold">{connection?.displayName ?? displayName}</h1>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <h2 className="text-sm font-semibold">
              {t("modelProviders.detail.connection")}
            </h2>
            <InfoTooltip ariaLabel={t("modelProviders.aria.connectionHelp")}>
              {t("modelProviders.help.connection")}
            </InfoTooltip>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              disabled={Boolean(busy)}
              size="sm"
              onClick={() => void beginAuthorization()}
            >

              {connectionReady
                ? t("modelProviders.actions.reauthorize")
                : t("modelProviders.actions.authorize")}
            </Button>
            <Button
              disabled={!connectionReady || Boolean(busy)}
              size="sm"
              variant="secondary"
              onClick={() => void syncNow()}
            >

              {t("modelProviders.actions.syncNow")}
            </Button>
            {connectionReady && <Button
              disabled={Boolean(busy)}
              size="sm"
              variant="secondary"
              onClick={() => setDisconnectOpen(true)}
            >

              {t("modelProviders.actions.disconnect")}
            </Button>}
          </div>
        </div>

        {authorization ? (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-[8px] border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-4 py-3">
            <div className="flex min-w-0 items-center gap-1.5 text-sm">
              <span>{t("modelProviders.detail.authorizationSession")}</span>
              <InfoTooltip
                ariaLabel={t("modelProviders.aria.authorizationSessionHelp")}
              >
                {t("modelProviders.help.authorizationSession")}
              </InfoTooltip>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="secondary"
                onClick={() =>
                  window.open(
                    authorization.loginUrl,
                    "_blank",
                    "noopener,noreferrer",
                  )
                }
              >

                {t("modelProviders.actions.openAuthorizationPage")}
              </Button>
              <Button
                disabled={checkingAuthorization}
                size="sm"
                variant="secondary"
                onClick={() => void checkAuthorization()}
              >

                {t("modelProviders.actions.checkAuthorization")}
              </Button>
            </div>
          </div>
        ) : null}

        <dl className="grid gap-4 text-sm sm:grid-cols-2 xl:grid-cols-4">
          <div>
            <DetailLabel
              help={t("modelProviders.help.serverBaseUrl")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.serverBaseUrl"),
              })}
              label={t("modelProviders.detail.serverBaseUrl")}
            />
            <dd className="mt-1 break-all font-mono text-xs">
              {connection?.serverBaseUrl ?? "-"}
            </dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.lastSyncAt")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.lastSyncAt"),
              })}
              label={t("modelProviders.detail.lastSyncAt")}
            />
            <dd className="mt-1">
              {connection?.lastSyncAt
                ? formatDateTime(connection.lastSyncAt, {
                    dateStyle: "medium",
                    timeStyle: "short",
                  })
                : t("modelProviders.values.neverSynced")}
            </dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.catalogModels")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.catalogModels"),
              })}
              label={t("modelProviders.detail.catalogModels")}
            />
            <dd className="mt-1">{connection?.catalogModelCount ?? 0}</dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.authorizationExpiresAt")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.authorizationExpiresAt"),
              })}
              label={t("modelProviders.detail.authorizationExpiresAt")}
            />
            <dd className="mt-1">
              {connection?.authorizationExpiresAt
                ? formatDateTime(connection.authorizationExpiresAt, {
                    dateStyle: "medium",
                    timeStyle: "short",
                  })
                : t("modelProviders.values.notProvided")}
            </dd>
          </div>
        </dl>

        {connection?.lastError ? (
          <p className="rounded-[8px] bg-[var(--color-error-container)] px-3 py-2 text-sm text-[var(--color-on-error-container)]">
            {t("modelProviders.detail.lastError", {
              error: connection.lastError,
            })}
          </p>
        ) : null}
      </SurfaceCard>

      {connectionReady && <SurfaceCard>
        <div className="flex items-center gap-2">
          <h2 className="text-sm font-semibold">
            {t("modelProviders.detail.account")}
          </h2>
          <InfoTooltip ariaLabel={t("modelProviders.aria.accountHelp")}>
            {t("modelProviders.help.account")}
          </InfoTooltip>
        </div>
        <dl className="mt-5 grid gap-4 text-sm sm:grid-cols-4">
          <div>
            <DetailLabel help={t("modelProviders.help.nickname")} helpAriaLabel={t("modelProviders.aria.fieldHelp", { label: t("modelProviders.detail.nickname") })} label={t("modelProviders.detail.nickname")} />
            <dd className="mt-1">{accountBalance?.nickname?.trim() || t("modelProviders.values.notProvided")}</dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.username")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.username"),
              })}
              label={t("modelProviders.detail.username")}
            />
            <dd className="mt-1">
              {accountBalance?.username?.trim() || t("modelProviders.values.notProvided")}
            </dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.vipLevel")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.vipLevel"),
              })}
              label={t("modelProviders.detail.vipLevel")}
            />
            <dd className="mt-1">
              {accountBalance?.vipLevel === null || accountBalance?.vipLevel === undefined
                ? t("modelProviders.values.notProvided")
                : t("modelProviders.values.vipLevel", {
                    level: formatNumber(accountBalance.vipLevel),
                  })}
            </dd>
          </div>
          <div>
            <DetailLabel
              help={t("modelProviders.help.remainingPoints")}
              helpAriaLabel={t("modelProviders.aria.fieldHelp", {
                label: t("modelProviders.detail.remainingPoints"),
              })}
              label={t("modelProviders.detail.remainingPoints")}
            />
            <dd className="mt-1" title={accountBalance?.remainingPoints == null ? undefined : formatNumber(accountBalance.remainingPoints, { maximumFractionDigits: 20 })}>
              {accountBalance?.remainingPoints === null || accountBalance?.remainingPoints === undefined
                ? t("modelProviders.values.notProvided")
                : formatNumber(accountBalance.remainingPoints, { notation: "compact", compactDisplay: "short", maximumFractionDigits: 2 })}
            </dd>
          </div>
        </dl>
        {providerCode === "PersonAi" && <PersonAiBenefits key={connection?.personAiUserId} refresh={load} />}
      </SurfaceCard>}

      <ConfirmDialog
        cancelText={t("common:dialogSelect.cancel")}
        confirmText={t("modelProviders.disconnectDialog.confirm")}
        description={t("modelProviders.disconnectDialog.description")}
        open={disconnectOpen}
        pending={busy === "disconnect"}
        title={t("modelProviders.disconnectDialog.title")}
        onCancel={() => setDisconnectOpen(false)}
        onConfirm={() => {
          void disconnect();
        }}
      />
    </>
  );
}
