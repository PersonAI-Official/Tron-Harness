import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import {
  CircleCheck,
  CircleDashed,
  CircleHelp,
  CircleX,
  ExternalLink,
  LoaderCircle,
} from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Badge, type BadgeProps } from "@/components/ui/badge";
import { SelectInput } from "@/components/forms";
import { SelectItem } from "@/components/ui/select";
import { MarkdownContent } from "@/components/markdown-content/MarkdownContent";
import { useTabVisibility } from "@/components/editable-tabs";
import { cn } from "@/shared/lib/utils";
import {
  getCenterDetail,
  getCenterReleaseReadme,
  getCenterVersions,
  isCenterReleaseUnavailable,
  readEnqueuedPacks,
  readResolvedDependencies,
  type CenterDependencyStatus,
  type CenterEnqueuedPack,
  type CenterInstallResult,
  type CenterPack,
} from "../api/capabilityCenterApi";
import {
  getCapabilityQueue,
  type CapabilityQueueSnapshot,
} from "../api/capabilityQueueApi";
import {
  formatByteSize,
  formatCapabilityTierLabel,
  safeGithubRepoUrl,
} from "../model/platformLabels";

const DEPENDENCY_BADGE_VARIANT: Record<
  CenterDependencyStatus,
  NonNullable<BadgeProps["variant"]>
> = {
  installed: "outline",
  will_install: "info",
  upgrade_required: "warning",
  missing: "error",
};

function isDependencyStatus(
  status: string
): status is CenterDependencyStatus {
  return status in DEPENDENCY_BADGE_VARIANT;
}

/**
 * Observed state of one enqueued queue item. `null` while the snapshot does not
 * mention it; `unknown` is the terminal display state once polling stopped and
 * the item never reappeared (finished and evicted from the 30-entry log).
 */
type ProgressState = "waiting" | "running" | "succeeded" | "failed" | "unknown";

interface ProgressEntry {
  pack: CenterEnqueuedPack;
  state: ProgressState | null;
  error: string | null;
}

function resolveProgress(
  pack: CenterEnqueuedPack,
  snapshot: CapabilityQueueSnapshot | undefined
): ProgressEntry {
  const id = String(pack.queueItemId);
  const pending = snapshot?.items.find((item) => item.id === id);
  if (pending) {
    return {
      pack,
      state: pending.status === "running" ? "running" : "waiting",
      error: null,
    };
  }
  const finished = snapshot?.log.find((entry) => entry.id === id);
  if (finished) {
    return finished.succeeded
      ? { pack, state: "succeeded", error: null }
      : { pack, state: "failed", error: finished.error };
  }
  return { pack, state: null, error: null };
}

function isSettled(entry: ProgressEntry) {
  return entry.state === "succeeded" || entry.state === "failed";
}

/** The item is still in the queue snapshot, so there is something to poll for. */
function isTracked(entry: ProgressEntry) {
  return entry.state === "waiting" || entry.state === "running";
}

const PROGRESS_BADGE_VARIANT: Record<ProgressState, NonNullable<BadgeProps["variant"]>> = {
  waiting: "outline",
  running: "info",
  succeeded: "success",
  failed: "error",
  unknown: "secondary",
};

interface Props {
  pack: CenterPack;
  busy: boolean;
  queuedPackIds?: Set<string>;
  error: Error | null;
  onReviewChange: () => void;
  onClose: () => void;
  /** May resolve with the install result so the dialog can track enqueued packs. */
  onInstall: (
    releaseId: string,
    installedVersion: string | null,
    expectedSha256: string
  ) => Promise<CenterInstallResult | undefined> | void;
}
export function CapabilityReleaseDialog({
  pack,
  busy,
  queuedPackIds,
  error,
  onReviewChange,
  onClose,
  onInstall,
}: Props) {
  const { t, i18n } = useTranslation("pages");
  const text = (key: string, options?: Record<string, unknown>) =>
    t(`capabilityCenter.${key}`, options);
  const [releaseId, setReleaseId] = useState(pack.releaseId!);
  const [releaseVersion, setReleaseVersion] = useState(pack.version);
  const [versionPage, setVersionPage] = useState(1);
  const [readmeOverride, setReadmeOverride] = useState<{
    releaseId: string;
    content: string;
    readmeUrl: string;
  } | null>(null);
  const [progress, setProgress] = useState<CenterEnqueuedPack[] | null>(null);
  // Client time when the enqueued packs were returned; queue snapshots older
  // than this predate the install and cannot settle any enqueued item.
  const [progressSince, setProgressSince] = useState(0);
  const tabActive = useTabVisibility();
  const client = useQueryClient();
  const [unavailableReleases, setUnavailableReleases] = useState<Set<string>>(
    () => new Set()
  );
  const isDirectGithub = releaseId.startsWith("gh:");
  const detail = useQuery({
    queryKey: ["capability-center", "detail", releaseId, i18n.resolvedLanguage],
    queryFn: ({ signal }) => getCenterDetail(releaseId, signal),
    retry: false,
    enabled: !unavailableReleases.has(releaseId),
  });
  // Shares the center's queue query, so the page-level polling and invalidations
  // keep this snapshot current. Polling only continues while an enqueued item is
  // still in the queue: once every item is either in the log or gone from both
  // `items` and the 30-entry `log`, nothing can change, so polling stops instead
  // of running forever. A snapshot older than the install cannot settle anything.
  const queue = useQuery({
    queryKey: ["capability-queue"],
    queryFn: ({ signal }) => getCapabilityQueue(signal),
    enabled: progress !== null,
    retry: false,
    refetchInterval: (current) => {
      if (!tabActive || !progress) return false;
      const snapshot = current.state;
      if (snapshot.status === "error") return false;
      if (snapshot.dataUpdatedAt <= progressSince) return 2000;
      return progress.some((item) => isTracked(resolveProgress(item, snapshot.data)))
        ? 2000
        : false;
    },
  });
  const unavailable =
    unavailableReleases.has(releaseId) ||
    isCenterReleaseUnavailable(detail.error) ||
    isCenterReleaseUnavailable(error);
  useEffect(() => {
    if (!unavailable || unavailableReleases.has(releaseId)) return;
    setUnavailableReleases((previous) => new Set(previous).add(releaseId));
    // Refresh discover/installed projections and published history without retrying this release.
    void Promise.all([
      client.invalidateQueries({ queryKey: ["capability-center", "page"] }),
      client.invalidateQueries({
        queryKey: ["capability-center", "categories"],
      }),
      client.invalidateQueries({
        queryKey: ["capability-center", "versions", pack.packId],
      }),
    ]);
  }, [client, pack.packId, releaseId, unavailable, unavailableReleases]);
  const versions = useQuery({
    queryKey: ["capability-center", "versions", pack.packId, versionPage],
    queryFn: ({ signal }) =>
      getCenterVersions(pack.packId, versionPage, signal),
    retry: false,
    enabled: !isDirectGithub && Boolean(pack.packId),
  });
  const data = detail.data;
  const activeReadme =
    readmeOverride && readmeOverride.releaseId === releaseId
      ? readmeOverride.content
      : data?.readme ?? null;
  const activeReadmeBaseUrl =
    readmeOverride && readmeOverride.releaseId === releaseId
      ? readmeOverride.readmeUrl
      : data?.readmeUrl ?? data?.pack.repoUrl ?? null;
  const handleRelativeReadmeClick = useCallback(
    async (fileName: string) => {
      try {
        const next = await getCenterReleaseReadme(releaseId, fileName);
        setReadmeOverride({
          releaseId,
          content: next.content,
          readmeUrl: next.readmeUrl,
        });
      } catch {
        // Keep the currently displayed README if the sibling file cannot be loaded.
      }
    },
    [releaseId]
  );
  const displayPack = data?.pack ?? pack;
  const queued = Boolean(queuedPackIds?.has(displayPack.packId));
  const sizeLabel = formatByteSize(displayPack.fileSize, i18n.language);
  const options = (versions.data?.records ?? []).filter(
    (version) => !unavailableReleases.has(version.releaseId)
  );
  const selectedVersion =
    options.find((v) => v.releaseId === releaseId)?.version ??
    data?.pack.version ??
    releaseVersion;
  const repoHref = safeGithubRepoUrl(displayPack.repoUrl);
  const architectureLabel = formatCapabilityTierLabel(displayPack, {
    universal: text("universal"),
    declarative: text("runtimeTier.declarative"),
    wasm: text("runtimeTier.wasm"),
    native: text("runtimeTier.native"),
    platformCount: (count: number) => text("platformCount", { count }),
  });
  const resolvedDependencies = readResolvedDependencies(data);
  const missingDependencies = resolvedDependencies.filter(
    (dependency) => dependency.status === "missing"
  );
  const pendingDependencies = resolvedDependencies.filter(
    (dependency) =>
      dependency.status === "will_install" ||
      dependency.status === "upgrade_required"
  );
  const nameList = useMemo(
    () =>
      new Intl.ListFormat(i18n.language, { style: "short", type: "unit" }),
    [i18n.language]
  );
  const dependencyName = (dependency: { packId: string; name: string }) =>
    dependency.name || dependency.packId;
  const missingNotice =
    missingDependencies.length > 0
      ? text("missingDependencyNotice", {
          names: nameList.format(missingDependencies.map(dependencyName)),
        })
      : null;
  const willInstallNotice =
    pendingDependencies.length > 0 && progress === null
      ? text("willInstallNotice", {
          count: pendingDependencies.length,
          names: nameList.format(pendingDependencies.map(dependencyName)),
        })
      : null;
  const progressEntries = useMemo(
    () => progress?.map((item) => resolveProgress(item, queue.data)) ?? [],
    [progress, queue.data]
  );
  // Items missing from a snapshot newer than the install have finished and been
  // evicted from the log, so they count as done and are shown as unknown.
  const tracking =
    queue.dataUpdatedAt <= progressSince || progressEntries.some(isTracked);
  const settledCount = progressEntries.filter(
    (entry) => isSettled(entry) || (!tracking && entry.state === null)
  ).length;
  const allSettled =
    progress !== null && progress.length > 0 && settledCount === progress.length;
  const handleInstall = async () => {
    if (!data) return;
    try {
      const result = await onInstall(
        releaseId,
        data.pack.installedVersion,
        data.sha256
      );
      const enqueued = readEnqueuedPacks(result);
      if (enqueued.length > 0) {
        setProgress(enqueued);
        setProgressSince(Date.now());
      }
    } catch {
      // The owner surfaces install failures through `error`.
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-2xl" showCloseButton={!busy}>
        <div className="space-y-2 pr-7">
          <DialogTitle className="break-words text-lg">
            {displayPack.name}
          </DialogTitle>
          <DialogDescription className="break-all font-mono text-xs">
            {displayPack.packId}
          </DialogDescription>
        </div>
        {progress ? (
          <section className="space-y-3">
            <h3 className="text-sm font-medium">
              {text("installProgress.title")}
            </h3>
            <p
              role="status"
              aria-live="polite"
              className="text-xs tabular-nums text-[var(--color-on-surface-variant)]"
            >
              {text("installProgress.count", {
                done: settledCount,
                total: progress.length,
              })}
              {!allSettled && queue.data?.agentBusy
                ? ` · ${text("queue.agentBusy")}`
                : null}
            </p>
            <div
              role="progressbar"
              aria-label={text("installProgress.title")}
              aria-valuemin={0}
              aria-valuemax={progress.length}
              aria-valuenow={settledCount}
              className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--color-surface-container)]"
            >
              <div
                className="h-full rounded-full bg-primary transition-[width] motion-reduce:transition-none"
                style={{
                  width: `${(settledCount / progress.length) * 100}%`,
                }}
              />
            </div>
            {queue.isError && (
              <p role="alert" className="text-sm text-[var(--color-error)]">
                {text("queue.loadFailed")}{" "}
                <Button variant="link" onClick={() => void queue.refetch()}>
                  {text("retry")}
                </Button>
              </p>
            )}
            <ol className="divide-y divide-[var(--color-outline-variant)]">
              {progressEntries.map(({ pack: enqueued, state, error }, index) => {
                const shown: ProgressState = state ?? (tracking ? "waiting" : "unknown");
                return (
                  <li
                    key={enqueued.queueItemId}
                    className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 py-2 text-sm"
                  >
                    <span className="w-6 shrink-0 text-xs tabular-nums text-[var(--color-on-surface-variant)]">
                      {String(index + 1).padStart(2, "0")}
                    </span>
                    <span
                      aria-hidden="true"
                      className={cn(
                        "shrink-0 [&_svg]:size-4",
                        state === "succeeded" &&
                          "text-[var(--color-success)]",
                        state === "failed" && "text-[var(--color-error)]"
                      )}
                    >
                      {state === "succeeded" ? (
                        <CircleCheck />
                      ) : state === "failed" ? (
                        <CircleX />
                      ) : state === "running" ? (
                        <LoaderCircle className="animate-spin motion-reduce:animate-none" />
                      ) : shown === "unknown" ? (
                        <CircleHelp className="text-[var(--color-on-surface-variant)]" />
                      ) : (
                        <CircleDashed className="text-[var(--color-on-surface-variant)]" />
                      )}
                    </span>
                    <span className="min-w-0 flex-1 break-words">
                      {enqueued.packName || enqueued.packId}
                    </span>
                    <Badge variant={PROGRESS_BADGE_VARIANT[shown]}>
                      {text(
                        shown === "running"
                          ? "queue.installing"
                          : shown === "unknown"
                            ? "installProgress.unknown"
                            : `queue.${shown}`
                      )}
                    </Badge>
                    {error && (
                      <p className="basis-full break-words text-xs leading-5 text-[var(--color-error)]">
                        {error}
                      </p>
                    )}
                  </li>
                );
              })}
            </ol>
          </section>
        ) : (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {!isDirectGithub ? (
                <>
                  <label className="flex items-center gap-2 text-sm">
                    {text("version")}
                    <SelectInput
                      value={releaseId}
                      disabled={busy || versions.isLoading}
                      aria-label={text("version")}
                      className="w-40"
                      onValueChange={(value) => {
                        if (value) {
                          onReviewChange();
                          setReleaseVersion(
                            options.find(
                              (version) => version.releaseId === String(value)
                            )?.version ?? releaseVersion
                          );
                          setReleaseId(String(value));
                        }
                      }}
                    >
                      {!options.some((v) => v.releaseId === releaseId) && (
                        <SelectItem value={releaseId} disabled={unavailable}>
                          {selectedVersion}
                          {unavailable ? ` · ${text("unavailableVersion")}` : ""}
                        </SelectItem>
                      )}
                      {options.map((v) => (
                        <SelectItem key={v.releaseId} value={v.releaseId}>
                          {v.version}
                        </SelectItem>
                      ))}
                    </SelectInput>
                  </label>
                  {(versionPage > 1 || (versions.data?.total ?? 0) > 20) && (
                    <>
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={busy || versionPage === 1 || versions.isFetching}
                        onClick={() => setVersionPage((p) => p - 1)}
                      >
                        {text("newerVersions")}
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={
                          busy ||
                          !versions.data ||
                          versionPage * 20 >= versions.data.total ||
                          versions.isFetching
                        }
                        onClick={() => setVersionPage((p) => p + 1)}
                      >
                        {text("olderVersions")}
                      </Button>
                    </>
                  )}
                </>
              ) : (
                <Badge variant="outline" className="font-mono">
                  {selectedVersion}
                </Badge>
              )}
              <Badge variant="outline">
                {text(`sources.${displayPack.source}`)}
              </Badge>
              {!displayPack.compatibleWithCurrentPlatform && (
                <Badge variant="warning">{text("incompatiblePlatform")}</Badge>
              )}
            </div>
            {!isDirectGithub && versions.isError && (
              <p role="alert" className="text-sm text-[var(--color-warning)]">
                {text("versionsFailed")}{" "}
                <Button variant="link" onClick={() => void versions.refetch()}>
                  {text("retry")}
                </Button>
              </p>
            )}
            {unavailable ? (
              <div
                role="alert"
                className="space-y-2 rounded-md bg-[var(--color-surface-container)] p-4 text-sm"
              >
                <p className="font-medium">{text("releaseUnavailable")}</p>
                <p className="leading-6 text-[var(--color-on-surface-variant)]">
                  {text("releaseUnavailableHint")}
                </p>
              </div>
            ) : detail.isLoading ? (
              <div
                role="status"
                className="flex items-center gap-2 py-6 text-sm text-[var(--color-on-surface-variant)]"
              >
                <LoaderCircle
                  size={16}
                  className="animate-spin motion-reduce:animate-none"
                />
                {text("loading")}
              </div>
            ) : detail.isError ? (
              <div role="alert" className="space-y-2">
                <p className="text-sm text-[var(--color-error)]">
                  {detail.error.message}
                </p>
                <Button variant="outline" onClick={() => void detail.refetch()}>
                  {text("retry")}
                </Button>
              </div>
            ) : (
              data && (
                <>
                  <p className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-on-surface-variant)]">
                    {data.pack.description}
                  </p>
                  <dl className="grid grid-cols-2 gap-4 border-y border-[var(--color-outline-variant)] py-4 text-sm sm:grid-cols-3">
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("author")}
                      </dt>
                      <dd className="mt-1 break-words">{data.pack.author}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("stars")}
                      </dt>
                      <dd className="mt-1 break-words tabular-nums">
                        {data.pack.stars == null
                          ? "—"
                          : new Intl.NumberFormat(i18n.language).format(
                              data.pack.stars
                            )}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("downloads")}
                      </dt>
                      <dd className="mt-1 break-words tabular-nums">
                        {data.pack.downloads == null
                          ? "—"
                          : new Intl.NumberFormat(i18n.language).format(
                              data.pack.downloads
                            )}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("architecture")}
                      </dt>
                      <dd className="mt-1 break-words">{architectureLabel}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("framework")}
                      </dt>
                      <dd className="mt-1 break-words font-mono text-xs">
                        {data.manifest.framework}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("size")}
                      </dt>
                      <dd className="mt-1 break-words tabular-nums">{sizeLabel}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("installedVersion")}
                      </dt>
                      <dd className="mt-1 break-words">
                        {data.pack.installedVersion ?? text("notInstalled")}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-xs text-[var(--color-on-surface-variant)]">
                        {text("signature")}
                      </dt>
                      <dd className="mt-1 break-words">
                        {data.signingKeyId ?? text("unsigned")}
                      </dd>
                    </div>
                    {repoHref && (
                      <div className="col-span-2 sm:col-span-1">
                        <dt className="text-xs text-[var(--color-on-surface-variant)]">
                          {text("repository")}
                        </dt>
                        <dd className="mt-1 break-all">
                          <a
                            href={repoHref}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="inline-flex items-center gap-1 text-xs underline underline-offset-2 hover:text-foreground"
                          >
                            {repoHref.replace("https://github.com/", "")}
                            <ExternalLink size={12} aria-hidden="true" />
                          </a>
                        </dd>
                      </div>
                    )}
                  </dl>
                  <div
                    className={cn(
                      "grid gap-4",
                      resolvedDependencies.length === 0 && "sm:grid-cols-2"
                    )}
                  >
                    <section className="min-w-0">
                      <h3 className="mb-2 text-sm font-medium">
                        {text("permissions")}
                      </h3>
                      <ul className="space-y-1 break-all font-mono text-xs">
                        {data.manifest.permissions?.length ? (
                          data.manifest.permissions.map((p) => <li key={p}>{p}</li>)
                        ) : (
                          <li className="font-sans text-[var(--color-on-surface-variant)]">
                            {text("noneDeclared")}
                          </li>
                        )}
                      </ul>
                    </section>
                    {resolvedDependencies.length === 0 && (
                      <section className="min-w-0">
                        <h3 className="mb-2 text-sm font-medium">
                          {text("dependencies")}
                        </h3>
                        <ul className="space-y-1 break-all font-mono text-xs">
                          {data.manifest.dependencies?.length ? (
                            data.manifest.dependencies.map((d) => (
                              <li key={d.id}>
                                {d.id} {d.version}
                              </li>
                            ))
                          ) : (
                            <li className="font-sans text-[var(--color-on-surface-variant)]">
                              {text("noneDeclared")}
                            </li>
                          )}
                        </ul>
                      </section>
                    )}
                  </div>
                  {resolvedDependencies.length > 0 && (
                    <section className="min-w-0">
                      <h3 className="mb-2 text-sm font-medium">
                        {text("dependencyTree")}
                      </h3>
                      <div className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-x-4 border-b border-[var(--color-outline-variant)] pb-2 text-xs text-[var(--color-on-surface-variant)]">
                        <span>{text("dependencyPack")}</span>
                        <span>
                          {text("requiredVersion")}
                          <span aria-hidden="true"> → </span>
                          {text("resolvedVersion")}
                        </span>
                        <span>{text("status")}</span>
                      </div>
                      <ul className="divide-y divide-[var(--color-outline-variant)]">
                        {resolvedDependencies.map((dependency) => (
                          <li
                            key={dependency.packId}
                            className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-x-4 gap-y-1 py-2 text-sm"
                          >
                            <span className="min-w-0">
                              <span className="break-words font-medium">
                                {dependencyName(dependency)}
                              </span>
                              <span className="ml-2 break-all font-mono text-xs text-[var(--color-on-surface-variant)]">
                                {dependency.packId}
                              </span>
                            </span>
                            <span className="font-mono text-xs">
                              <span className="sr-only">
                                {text("requiredVersion")}{" "}
                              </span>
                              {dependency.requiredVersion ?? "—"}
                              <span aria-hidden="true"> → </span>
                              <span className="sr-only">
                                {text("resolvedVersion")}{" "}
                              </span>
                              <span
                                className={cn(
                                  !dependency.resolvedVersion &&
                                    "text-[var(--color-on-surface-variant)]"
                                )}
                              >
                                {dependency.resolvedVersion ?? "—"}
                              </span>
                            </span>
                            {isDependencyStatus(dependency.status) ? (
                              <Badge variant={DEPENDENCY_BADGE_VARIANT[dependency.status]}>
                                {text(`dependencyStatus.${dependency.status}`)}
                              </Badge>
                            ) : (
                              // Unknown statuses from a newer backend stay readable.
                              <Badge variant="outline">{dependency.status}</Badge>
                            )}
                          </li>
                        ))}
                      </ul>
                    </section>
                  )}
                  {missingNotice && (
                    <p role="alert" className="text-sm text-[var(--color-error)]">
                      {missingNotice}
                    </p>
                  )}
                  {data.releaseNotes && (
                    <section>
                      <h3 className="mb-2 font-medium">{text("releaseNotes")}</h3>
                      <MarkdownContent
                        content={data.releaseNotes}
                        untrustedExternal
                      />
                    </section>
                  )}
                  {activeReadme && (
                    <details className="min-w-0">
                      <summary className="cursor-pointer py-2 text-sm font-medium">
                        {text("readme")}
                      </summary>
                      <MarkdownContent
                        content={activeReadme}
                        untrustedExternal
                        baseUrl={activeReadmeBaseUrl}
                        onRelativeReadmeClick={handleRelativeReadmeClick}
                      />
                    </details>
                  )}
                  {data.installBlockReason && (
                    <p
                      role="status"
                      className="text-sm text-[var(--color-warning)]"
                    >
                      {text("blocked")}: {data.installBlockReason}
                    </p>
                  )}
                </>
              )
            )}
            {error && !unavailable && (
              <p
                role="alert"
                className="break-words text-sm text-[var(--color-error)]"
              >
                {error.message}
              </p>
            )}
          </>
        )}
        <DialogFooter className="flex-col sm:flex-col sm:items-end">
          <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end">
            {progress ? (
              <Button data-dialog-primary onClick={onClose}>
                {text("close")}
              </Button>
            ) : (
              <>
                <Button variant="outline" disabled={busy} onClick={onClose}>
                  {text(unavailable ? "backToCenter" : "close")}
                </Button>
                <Button
                  data-dialog-primary
                  disabled={
                    busy ||
                    queued ||
                    unavailable ||
                    missingDependencies.length > 0 ||
                    !data?.installable ||
                    !data?.sha256 ||
                    detail.isFetching ||
                    detail.isError
                  }
                  onClick={() => void handleInstall()}
                >
                  {busy && (
                    <LoaderCircle
                      size={16}
                      aria-hidden="true"
                      className="animate-spin motion-reduce:animate-none"
                    />
                  )}
                  {text(
                    busy
                      ? "working"
                      : queued
                      ? "queue.queued"
                      : data?.pack.installedVersion
                      ? "confirmUpdate"
                      : "confirmInstall"
                  )}
                </Button>
              </>
            )}
          </div>
          {willInstallNotice && (
            <p className="text-xs leading-5 text-[var(--color-on-surface-variant)] sm:text-right">
              {willInstallNotice}
            </p>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
