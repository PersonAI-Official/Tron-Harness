import { useEffect, useState, type ReactNode } from "react";
import { Link } from "react-router";
import { useTranslation } from "react-i18next";

import { DataTable, type DataTableColumn } from "@/components/data-table";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { SurfaceCard } from "@/shared";
import {
  listExtensionImplementations,
  setExtensionImplementationEnabled,
  type ExtensionImplementationRecord,
} from "../api/capabilityApi";

const EXTENSION_POINT_ORDER = [
  "model", "tool", "tool-policy", "skill", "observe", "context", "runtime", "external-agent", "storage",
] as const;

function recordKey(record: ExtensionImplementationRecord) {
  return `${record.extensionPoint}:${record.implementationId}`;
}

export function CapabilityConfigurationPage() {
  const { t, i18n } = useTranslation(["shell", "pages"]);
  const [records, setRecords] = useState<ExtensionImplementationRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [activePoint, setActivePoint] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setLoadError(null);
    setActionError(null);
    listExtensionImplementations(controller.signal).then((items) => {
      if (!controller.signal.aborted) setRecords(items);
    }).catch((reason: unknown) => {
      if (!controller.signal.aborted) setLoadError(reason instanceof Error ? reason.message : String(reason));
    }).finally(() => {
      if (!controller.signal.aborted) setLoading(false);
    });
    return () => controller.abort();
  }, [revision, i18n.resolvedLanguage]);

  const pageT = (key: string) => t(`pages:capabilityManagement.${key}`);
  const label = (point: string) => t(`pages:capabilityManagement.extensionPoints.${point}`, {
    defaultValue: records.find((record) => record.extensionPoint === point)?.extensionName ?? point,
  });
  const points = [
    ...EXTENSION_POINT_ORDER,
    ...Array.from(new Set(records.map((record) => record.extensionPoint)))
      .filter((point) => !EXTENSION_POINT_ORDER.some((known) => known === point)).sort(),
  ];
  const groups = points.map((point) => ({ point, items: records.filter((record) => record.extensionPoint === point) }));
  const selectedPoint = groups.some(({ point }) => point === activePoint) ? activePoint ?? undefined : groups[0]?.point;
  const busy = busyKey !== null;

  const changeImplementation = async (record: ExtensionImplementationRecord, enabled: boolean) => {
    if (busy) return;
    setBusyKey(recordKey(record));
    setActionError(null);
    try {
      setRecords(await setExtensionImplementationEnabled(record.extensionPoint, record.implementationId, enabled));
    } catch (reason: unknown) {
      setActionError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusyKey(null);
    }
  };

  const renderStatus = (record: ExtensionImplementationRecord): ReactNode => {
    const rowBusy = busyKey === recordKey(record);
    const canAct = record.canToggle && !busy;
    const packDisabled = record.packEnabled === false || record.status === "PackDisabled";
    // A required point with a single implementation is always enabled; it is
    // reported as `Required` instead of `Effective`.
    const checked = record.status === "Effective" || record.status === "Required";
    const ariaLabel = record.canToggle
      ? t(checked ? "pages:capabilityManagement.extensionToggle.disable" : "pages:capabilityManagement.extensionToggle.enable", {
        implementation: record.implementation,
      })
      : packDisabled
        ? t("pages:capabilityManagement.extensionToggle.packDisabled", { implementation: record.implementation })
        : record.status === "Required"
          ? t("pages:capabilityManagement.extensionToggle.required", { implementation: record.implementation })
          : record.selectionMode === "SingleRequired" && checked
            ? t("pages:capabilityManagement.extensionToggle.lockedActive", { implementation: record.implementation })
            : t("pages:capabilityManagement.extensionToggle.unavailable", { implementation: record.implementation });
    return (
      <div className="flex flex-wrap items-center gap-2" title={canAct ? undefined : ariaLabel}>
        <Switch
          checked={checked}
          disabled={!canAct}
          aria-label={ariaLabel}
          aria-busy={rowBusy || undefined}
          onCheckedChange={(next) => void changeImplementation(record, next)}
        />
        {packDisabled ? (
          <Badge variant="warning" size="sm">{pageT("implementationStatus.PackDisabled")}</Badge>
        ) : null}
      </div>
    );
  };

  const renderActions = (record: ExtensionImplementationRecord): ReactNode => {
    if (!record.providerPackConfigurable) {
      return <span className="text-[var(--color-on-surface-variant)]">-</span>;
    }
    return (
      <Button
        size="sm"
        variant="outline"
        nativeButton={false}
        aria-label={t("pages:capabilityManagement.openSettingsFor", {
          pack: record.providerPackName?.trim() || record.providerPackId,
        })}
        render={<Link to={`/settings/capability-packs/${encodeURIComponent(record.providerPackId)}?tab=settings`} />}
      >
        {pageT("settingsAction")}
      </Button>
    );
  };

  const columns: DataTableColumn<ExtensionImplementationRecord>[] = [
    {
      id: "implementation",
      header: pageT("implementationName"),
      width: "24%",
      cellClassName: "whitespace-normal align-top",
      render: (record) => (
        <p
          className="break-words font-medium text-[var(--color-on-surface)]"
          title={record.implementationId}
        >
          {record.implementation}
        </p>
      ),
    },
    {
      id: "description",
      header: pageT("implementationDescription"),
      width: "28%",
      cellClassName: "whitespace-normal align-top",
      render: (record) => (
        <p className="whitespace-pre-wrap break-words text-sm text-[var(--color-on-surface-variant)]">
          {record.description?.trim() || pageT("noDescription")}
        </p>
      ),
    },
    {
      id: "provider",
      header: pageT("providedBy"),
      width: "20%",
      cellClassName: "whitespace-normal align-top",
      render: (record) => {
        const packName = record.providerPackName?.trim();
        if (!record.providerPackExists) {
          return packName
            ? <span className="break-words font-medium text-[var(--color-on-surface)]">{packName}</span>
            : <Badge variant="outline" size="sm">{pageT("systemCore")}</Badge>;
        }
        return (
          <Link
            to={`/settings/capability-packs/${encodeURIComponent(record.providerPackId)}`}
            className="break-words font-medium hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-focus-ring)]"
          >
            {packName || record.providerPackId}
          </Link>
        );
      },
    },
    {
      id: "status",
      header: pageT("status"),
      width: "16%",
      cellClassName: "whitespace-normal",
      render: renderStatus,
    },
    {
      id: "actions",
      header: pageT("actions"),
      align: "right",
      width: "12%",
      cellClassName: "whitespace-normal",
      render: renderActions,
    },
  ];

  return (
    <div data-theme-part="capability-configuration-page" className="space-y-5">
      {loadError ? (
        <SurfaceCard role="alert" className="border-[var(--color-error)]/30 bg-[var(--color-error-container)] text-sm text-[var(--color-on-error-container)]">
          {pageT("loadFailed")}: {loadError}
        </SurfaceCard>
      ) : null}
      {actionError ? (
        <SurfaceCard role="alert" className="border-[var(--color-error)]/30 bg-[var(--color-error-container)] text-sm text-[var(--color-on-error-container)]">
          {pageT("toggleFailed")}: {actionError}
        </SurfaceCard>
      ) : null}
      {loading && records.length === 0 ? (
        <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">{pageT("loading")}</p>
      ) : null}
      <Tabs
        value={selectedPoint ?? null}
        onValueChange={(value) => {
          if (typeof value === "string") setActivePoint(value);
        }}
        className="min-w-0"
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          {!loading || records.length > 0 ? (
            <TabsList
              aria-label={pageT("extensionPoint")}
              data-theme-part="capability-extension-tabs"
              className="max-w-full flex-wrap justify-start gap-1 box-border! bg-[var(--color-surface-container)] text-[var(--color-on-surface-variant)] group-data-horizontal/tabs:h-auto"
            >
              {groups.map(({ point, items }) => (
                <TabsTrigger
                  key={point}
                  value={point}
                  className="flex-none gap-2 px-3 text-[var(--color-on-surface-variant)] data-active:bg-[var(--color-surface)] data-active:text-[var(--color-on-surface)] dark:data-active:bg-[var(--color-surface-container-high)]"
                >
                  {label(point)}<span className="font-mono text-xs">{items.length}</span>
                </TabsTrigger>
              ))}
            </TabsList>
          ) : null}
          <Button
            className="ml-auto"
            size="sm"
            variant="outline"
            disabled={loading || busy}
            onClick={() => setRevision((value) => value + 1)}
          >
            {pageT("refresh")}
          </Button>
        </div>
        {!loading || records.length > 0 ? groups.map(({ point, items }) => {
          const responsibility = t(`pages:capabilityManagement.extensionPointDescriptions.${point}`, { defaultValue: "" }).trim();
          return (
            <TabsContent key={point} value={point} className="min-w-0 space-y-3">
              {responsibility ? (
                <div className="rounded-md bg-[var(--color-surface-container-low)] px-4 py-3">
                  <p className="text-[13px] leading-5 text-[var(--color-on-surface-variant)]">{responsibility}</p>
                </div>
              ) : null}
              <DataTable
                className="overflow-x-auto"
                rows={items}
                rowKey={recordKey}
                pagination={null}
                emptyState={pageT("emptyExtensions")}
                columns={columns}
                tableClassName="min-w-[960px]"
              />
            </TabsContent>
          );
        }) : null}
      </Tabs>
    </div>
  );
}
