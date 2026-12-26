import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertTriangle, LoaderCircle, PackageSearch } from "lucide-react";
import { Button } from "@/components/ui/button";
import { SelectInput } from "@/components/forms";
import { SelectItem } from "@/components/ui/select";
import { SearchField } from "@/components/search-field/SearchField";
import { TablePagination } from "@/components/table-pagination";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { useLocaleFormatters } from "@/shared/hooks/useLocaleFormatters";
import { cn } from "@/shared/lib/utils";
import { useCapabilityCenter } from "../hooks/useCapabilityCenter";
import {
  DURABLE_PACK_IN_USE,
  useCapabilityQueue,
} from "../hooks/useCapabilityQueue";
import { CapabilityCenterList } from "../components/CapabilityCenterList";
import {
  CapabilityExecutionQueueDialog,
  CapabilityOperationLogDialog,
} from "../components/CapabilityQueueDialogs";
import { CapabilityCenterSettingsDialog } from "../components/CapabilityCenterSettingsDialog";
import { CapabilityReleaseDialog } from "../components/CapabilityReleaseDialog";
import { GithubInstallDialog } from "../components/GithubInstallDialog";
import type { CenterPack, CenterStatus } from "../api/capabilityCenterApi";

export function CapabilityPacksPage() {
  const { t } = useTranslation("pages");
  const { formatNumber } = useLocaleFormatters();
  const text = (key: string, options?: { defaultValue?: string }) =>
    t(`capabilityCenter.${key}`, options);
  const [selected, setSelected] = useState<CenterPack | null>(null);
  const [remove, setRemove] = useState<CenterPack | null>(null);
  const [forceRemove, setForceRemove] = useState<Pick<
    CenterPack,
    "packId" | "name"
  > | null>(null);
  const [pendingImport, setPendingImport] = useState<File | null>(null);
  const [queueOpen, setQueueOpen] = useState(false);
  const [logOpen, setLogOpen] = useState(false);
  const [githubOpen, setGithubOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const queue = useCapabilityQueue({
    onForceUninstallRequired: (entry) => {
      setRemove((current) =>
        current?.packId === entry.packId ? null : current
      );
      setForceRemove({ packId: entry.packId, name: entry.packName });
    },
  });
  const {
    query,
    filters,
    search,
    page,
    categories,
    mutation,
    execute,
    refresh,
  } = useCapabilityCenter({
    onLocalImportQueued: queue.markLocalImport,
  });
  const busy = mutation.isPending || queue.pending;
  const data = page.data;
  const records = data?.records ?? [];
  const total = data?.total ?? 0;
  const activeView =
    query.status === "updatable"
      ? "updatable"
      : ["enabled", "disabled", "installed"].includes(query.status)
        ? "installed"
        : "all";
  const openDetail = (pack: CenterPack) => {
    mutation.reset();
    setSelected(pack);
  };

  return (
    <div data-theme-part="capability-packs-page" className="min-w-0 space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div
          role="group"
          aria-label={text("view")}
          className="inline-flex w-fit max-w-full flex-wrap items-center gap-0.5 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-1"
        >
          {(["all", "installed", "updatable"] as const).map((status) => {
            const active = activeView === status;
            return (
              <Button
                key={status}
                size="sm"
                variant="ghost"
                aria-pressed={active}
                onClick={() => filters({ status })}
                className={cn(
                  "rounded-md border border-transparent",
                  active
                    ? "bg-[var(--color-primary-container)] font-semibold text-[var(--color-on-primary-container)] hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
                    : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-surface-container)] hover:text-[var(--color-on-surface)]"
                )}
              >
                {text(status === "all" ? "discover" : status)}
              </Button>
            );
          })}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => setQueueOpen(true)}
          >
            {text("queue.title")}({queue.query.data?.items.length ?? 0})
          </Button>
          <Button variant="outline" size="sm" onClick={() => setLogOpen(true)}>
            {text("queue.log")}
          </Button>
          <input
            ref={input}
            type="file"
            accept=".zip,application/zip"
            aria-label={text("import")}
            hidden
            disabled={busy}
            onChange={(event) => {
              mutation.reset();
              setPendingImport(event.target.files?.[0] ?? null);
              event.target.value = "";
            }}
          />
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => setGithubOpen(true)}
          >
            {text("installFromGithub")}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => input.current?.click()}
          >
            {text("import")}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={page.isFetching || busy}
            onClick={() => void refresh()}
          >
            {text("refresh")}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => setSettingsOpen(true)}
          >
            {text("settingsButton")}
          </Button>
        </div>
      </div>
      <div className="grid min-w-0 gap-2 sm:grid-cols-[minmax(0,1fr)_10rem_10rem]">
        <SearchField
          value={query.keyword}
          onChange={search}
          ariaLabel={text("search")}
          placeholder={text("search")}
          className="min-w-0"
        />
        <SelectInput
          aria-label={text("source")}
          value={query.source}
          onValueChange={(v) => filters({ source: String(v ?? "") })}
          className="w-full"
        >
          <SelectItem value="">{text("allSources")}</SelectItem>
          <SelectItem value="official">{text("sources.official")}</SelectItem>
          <SelectItem value="local">{text("sources.local")}</SelectItem>
          <SelectItem value="third_party">
            {text("sources.third_party")}
          </SelectItem>
        </SelectInput>
        <SelectInput
          aria-label={text("status")}
          value={query.status}
          onValueChange={(v) => {
            if (v) filters({ status: v as CenterStatus });
          }}
          className="w-full"
        >
          {(
            ["all", "installed", "updatable", "enabled", "disabled"] as const
          ).map((s) => (
            <SelectItem key={s} value={s}>
              {text(s === "all" ? "allStatuses" : s)}
            </SelectItem>
          ))}
        </SelectInput>
      </div>
      <div className="grid min-w-0 gap-5 xl:grid-cols-[9rem_minmax(0,1fr)]">
        <nav
          aria-label={text("categories")}
          className="flex min-w-0 flex-wrap content-start gap-1 self-start rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-2 xl:flex-col xl:items-stretch"
        >
          <p className="w-full px-2 pb-1 text-xs font-medium text-[var(--color-on-surface-variant)]">
            {text("categories")}
          </p>
          <Button
            variant="ghost"
            size="sm"
            className={cn(
              "justify-start rounded-md border border-transparent",
              !query.category
                ? "bg-[var(--color-primary-container)] font-semibold text-[var(--color-on-primary-container)] hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
                : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-surface-container)] hover:text-[var(--color-on-surface)]"
            )}
            aria-pressed={!query.category}
            onClick={() => filters({ category: "" })}
          >
            {text("allCategories")}
          </Button>
          {categories.data?.categories.map((category) => (
            <Button
              key={category}
              variant="ghost"
              size="sm"
              className={cn(
                "h-auto min-h-8 justify-start whitespace-normal break-words rounded-md border border-transparent text-left",
                query.category === category
                  ? "bg-[var(--color-primary-container)] font-semibold text-[var(--color-on-primary-container)] hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
                  : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-surface-container)] hover:text-[var(--color-on-surface)]"
              )}
              aria-pressed={query.category === category}
              onClick={() => filters({ category })}
            >
              {text(`categoryNames.${category}`, { defaultValue: category })}
            </Button>
          ))}
          {categories.isError && (
            <Button
              variant="ghost"
              size="sm"
              className="h-auto whitespace-normal"
              onClick={() => void categories.refetch()}
            >
              {text("retryCategories")}
            </Button>
          )}
        </nav>
        <section
          className="min-w-0"
          aria-label={text("results")}
          aria-busy={page.isFetching}
        >
          {data?.updateCheckIncomplete && (
            <p
              role="status"
              className="mb-4 text-sm text-[var(--color-warning)]"
            >
              {text("incomplete")}
            </p>
          )}
          {page.isError ? (
            <div role="alert" className="space-y-3 py-8">
              <p className="text-sm text-[var(--color-error)]">
                {text("loadFailed")}: {page.error.message}
              </p>
              <Button variant="outline" onClick={() => void page.refetch()}>
                {text("retry")}
              </Button>
            </div>
          ) : page.isLoading ? (
            <div
              role="status"
              className="flex items-center gap-2 py-16 text-sm text-[var(--color-on-surface-variant)]"
            >
              <LoaderCircle
                size={16}
                className="animate-spin motion-reduce:animate-none"
              />
              {text("loading")}
            </div>
          ) : records.length === 0 ? (
            <div className="flex flex-col items-center gap-3 py-16 text-center">
              <PackageSearch
                size={28}
                className="text-[var(--color-on-surface-variant)]"
                aria-hidden="true"
              />
              <p className="text-sm">
                {text(query.status === "updatable" ? "noUpdates" : "empty")}
              </p>
              {(query.keyword || query.category || query.source) && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    filters({ keyword: "", category: "", source: "" })
                  }
                >
                  {text("clearFilters")}
                </Button>
              )}
            </div>
          ) : (
            <CapabilityCenterList
              records={records}
              busy={busy}
              queuedItems={queue.pendingItemsByPack}
              onDetail={openDetail}
              onToggle={(pack) => queue.toggle(pack)}
              onRemove={(pack) => {
                mutation.reset();
                setRemove(pack);
              }}
            />
          )}
          {!page.isError && data && (
            <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-[var(--color-outline-variant)] pt-4 text-xs text-[var(--color-on-surface-variant)]">
              <span>
                {t("capabilityCenter.range", {
                  start: formatNumber(
                    total ? (query.current - 1) * query.size + 1 : 0
                  ),
                  end: formatNumber(
                    Math.min(query.current * query.size, total)
                  ),
                  total: formatNumber(total),
                })}
              </span>
              <div className="min-w-0 flex-1">
                <TablePagination
                  page={query.current}
                  pageSize={query.size}
                  pageSizeOptions={[10, 20, 50]}
                  pageCount={Math.max(1, Math.ceil(total / query.size))}
                  totalItems={total}
                  startItem={total ? (query.current - 1) * query.size + 1 : 0}
                  endItem={Math.min(query.current * query.size, total)}
                  showRange={false}
                  onPageChange={
                    page.isFetching
                      ? undefined
                      : (current) => filters({ current })
                  }
                  onPageSizeChange={(size) => filters({ size })}
                />
              </div>
            </div>
          )}
        </section>
      </div>
      {selected && (
        <CapabilityReleaseDialog
          key={`${selected.packId}:${selected.releaseId ?? ""}`}
          pack={selected}
          busy={busy}
          queuedPackIds={queue.pendingPackIds}
          error={mutation.error}
          onReviewChange={() => mutation.reset()}
          onClose={() => setSelected(null)}
          onInstall={async (releaseId, installedVersion, expectedSha256) => {
            const outcome = await execute({
              kind: "install",
              releaseId,
              installedVersion,
              expectedSha256,
            });
            if (!outcome.ok) return;
            // A queued install keeps the dialog open so it can follow the enqueued
            // packs; immediate installs and failures keep the existing behaviour.
            const result = "status" in outcome.result ? outcome.result : undefined;
            if (result?.status !== "pending") setSelected(null);
            return result;
          }}
        />
      )}
      <GithubInstallDialog
        open={githubOpen}
        onOpenChange={setGithubOpen}
        onReviewPack={openDetail}
      />
      <CapabilityCenterSettingsDialog
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
      />
      <ConfirmDialog
        open={!!remove}
        title={text("uninstallTitle")}
        description={`${remove?.name ?? ""} — ${text("uninstallNotice")}`}
        pending={busy}
        cancelText={text("cancel")}
        confirmText={text("uninstall")}
        pendingText={text("working")}
        onCancel={() => setRemove(null)}
        onConfirm={() => {
          const pack = remove;
          if (!pack) return;
          void queue
            .uninstall(pack)
            .then((result) => {
              setRemove(null);
              // Unfinished durable runs still pin the package. Removing it needs
              // an explicit second confirmation that drops those runs' versions.
              if (result.code === DURABLE_PACK_IN_USE) {
                setForceRemove(pack);
              }
            })
            .catch(() => {});
        }}
      />
      <ConfirmDialog
        open={!!forceRemove}
        title={text("forceUninstallTitle")}
        description={`${forceRemove?.name ?? ""} — ${text("forceUninstallNotice")}`}
        pending={busy}
        cancelText={text("cancel")}
        confirmText={text("forceUninstall")}
        pendingText={text("working")}
        onCancel={() => setForceRemove(null)}
        onConfirm={() => {
          const pack = forceRemove;
          if (!pack) return;
          void queue
            .uninstall(pack, true)
            .then(() => setForceRemove(null))
            .catch(() => {});
        }}
      />
      <CapabilityExecutionQueueDialog
        open={queueOpen}
        onOpenChange={setQueueOpen}
        snapshot={queue.query.data}
        loading={queue.query.isLoading}
        error={queue.query.isError ? queue.query.error.message : null}
        onRetry={() => void queue.query.refetch()}
      />
      <CapabilityOperationLogDialog
        open={logOpen}
        onOpenChange={setLogOpen}
        snapshot={queue.query.data}
        loading={queue.query.isLoading}
        error={queue.query.isError ? queue.query.error.message : null}
        onRetry={() => void queue.query.refetch()}
      />
      <ConfirmDialog
        open={!!pendingImport}
        title={text("import")}
        tone="default"
        description={`${pendingImport?.name ?? ""} — ${text("importNotice")}`}
        confirmDisabled={Boolean(mutation.error)}
        pending={busy}
        cancelText={text("cancel")}
        confirmText={text("confirmImport")}
        pendingText={text("working")}
        onCancel={() => setPendingImport(null)}
        onConfirm={() => {
          const file = pendingImport;
          if (!file || mutation.error) return;
          void execute({ kind: "import", file }).then(({ ok }) => {
            if (ok) setPendingImport(null);
          });
        }}
      >
        {mutation.error ? (
          <div
            role="alert"
            className="mt-3 flex items-start gap-2 rounded-lg border border-[var(--color-warning)]/40 bg-[var(--color-warning)]/10 px-3 py-2 text-sm text-[var(--color-warning)]"
          >
            <AlertTriangle size={16} className="mt-0.5 shrink-0" aria-hidden="true" />
            <span className="min-w-0 break-words">{mutation.error.message}</span>
          </div>
        ) : null}
      </ConfirmDialog>
    </div>
  );
}
