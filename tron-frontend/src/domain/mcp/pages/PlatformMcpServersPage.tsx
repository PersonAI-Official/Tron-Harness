import { LoaderCircle, MoreHorizontal, MoreVertical } from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
} from "react";
import { createPortal } from "react-dom";
import { useNavigate } from "react-router";

import { useTranslation } from "react-i18next";

import {
  deletePlatformMcpServer,
  disablePlatformMcpServer,
  enablePlatformMcpServer,
  fetchPlatformMcpGateway,
  fetchPlatformMcpServers,
  updatePlatformMcpGateway,
  verifyPlatformMcpServer,
} from "@/domain/mcp/api";
import {
  deletePlatformMcpServerMock,
  disablePlatformMcpServerMock,
  enablePlatformMcpServerMock,
  getPlatformMcpGatewayMock,
  listPlatformMcpServersMock,
  updatePlatformMcpGatewayMock,
  verifyPlatformMcpServerMock,
} from "@/domain/mcp/mock";
import type { PlatformMcpGatewayConfig, PlatformMcpServerRecord } from "@/domain/mcp/model";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { DataTable } from "@/components/data-table";
import { SelectInput, ToggleSwitch } from "@/components/forms";
import { SearchField } from "@/components/search-field";
import { TablePagination } from "@/components/table-pagination";
import { ConfirmDialog } from "@/components/confirm-dialog";
import {
  PageHeader,
  SurfaceCard,
  useLocaleFormatters,
  useTablePagination,
} from "@/shared";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

import {
  formatPlatformMcpEndpoint,
  platformMcpServerEnabledTone,
  platformMcpServerStateTone,
} from "./mcpServerPageHelpers";
import {
  hasPendingMcpAuthReadiness,
  mcpAuthReadinessActionLabel,
  mcpAuthReadinessLabel,
  mcpAuthReadinessTone,
  readinessAction,
} from "./mcpAuthReadiness";
import { SelectItem } from "@/components/ui/select";

type StateFilter = "all" | "enabled" | "disabled";
type HealthFilter = "all" | "healthy" | "unhealthy" | "never_checked";
type BatchAction = "verify" | "disable" | "delete";
type ConfirmableAction = "disable" | "delete";

interface PendingConfirmation {
  action: ConfirmableAction;
  scope: "single" | "batch";
  records: PlatformMcpServerRecord[];
}

interface RowMenuState {
  left: number;
  serverCode: string;
  top: number;
  triggerElement: HTMLButtonElement;
}

function matchesStateFilter(record: PlatformMcpServerRecord, filter: StateFilter) {
  switch (filter) {
    case "enabled":
      return record.enabled;
    case "disabled":
      return !record.enabled;
    default:
      return true;
  }
}

function matchesHealthFilter(record: PlatformMcpServerRecord, filter: HealthFilter) {
  switch (filter) {
    case "healthy":
      return record.lastHealthStatus === "HEALTHY";
    case "unhealthy":
      return record.lastHealthStatus === "UNHEALTHY";
    case "never_checked":
      return record.lastHealthStatus === "NEVER_CHECKED";
    default:
      return true;
  }
}

export function PlatformMcpServersPage() {
  const navigate = useNavigate();
  const { t } = useTranslation(["pages"]);
  const toast = useToast();
  const { formatDateTime } = useLocaleFormatters();
  const dataSource = getServiceDataSource("mcp");
  const [gateway, setGateway] = useState<PlatformMcpGatewayConfig | null>(null);
  const [records, setRecords] = useState<PlatformMcpServerRecord[]>([]);
  const [search, setSearch] = useState("");
  const [stateFilter, setStateFilter] = useState<StateFilter>("all");
  const [healthFilter, setHealthFilter] = useState<HealthFilter>("all");
  const [selectedCodes, setSelectedCodes] = useState<Set<string>>(() => new Set());
  const [loading, setLoading] = useState(false);
  const [savingModules, setSavingModules] = useState(false);
  const [rowBusyCode, setRowBusyCode] = useState("");
  const [verifyingCode, setVerifyingCode] = useState("");
  const [batchVerifyingCodes, setBatchVerifyingCodes] = useState<Set<string>>(() => new Set());
  const [batchBusy, setBatchBusy] = useState<BatchAction | null>(null);
  const [batchTotal, setBatchTotal] = useState(0);
  const [pendingConfirmation, setPendingConfirmation] = useState<PendingConfirmation | null>(null);
  const batchInFlightRef = useRef(false);
  const verifyInFlightRef = useRef<string | null>(null);
  const [openRowMenu, setOpenRowMenu] = useState<RowMenuState | null>(null);
  const rowMenuRef = useRef<HTMLDivElement | null>(null);

  const pageT = (key: string, defaultValue: string, options?: Record<string, unknown>) => (
    t(`pages:settingsMcpServers.${key}`, { defaultValue, ...options })
  );
  const batchStatusText = batchBusy === "verify"
    ? pageT("table.batch.verifying", "Verifying {{count}} servers...", { count: batchTotal })
    : batchBusy === "disable"
      ? pageT("table.batch.disabling", "Disabling {{count}} servers...", { count: batchTotal })
      : batchBusy === "delete"
        ? pageT("table.batch.deletingMany", "Deleting {{count}} servers...", { count: batchTotal })
        : "";

  function healthLabel(status: PlatformMcpServerRecord["lastHealthStatus"]) {
    switch (status) {
      case "HEALTHY":
        return pageT("table.status.healthy", "Healthy");
      case "UNHEALTHY":
        return pageT("table.status.unhealthy", "Unhealthy");
      default:
        return pageT("table.status.neverChecked", "Never checked");
    }
  }

  function transportLabel(transportKind: PlatformMcpServerRecord["transportKind"]) {
    return transportKind === "stdio"
      ? pageT("table.transport.stdio", "STDIO")
      : pageT("table.transport.streamableHttp", "Streamable HTTP");
  }

  const filteredRecords = useMemo(
    () => records.filter((record) => (
      matchesStateFilter(record, stateFilter) && matchesHealthFilter(record, healthFilter)
    )),
    [healthFilter, records, stateFilter],
  );
  const pagination = useTablePagination(filteredRecords);
  const selectedRecords = useMemo(
    () => records.filter((record) => selectedCodes.has(record.serverCode)),
    [records, selectedCodes],
  );
  const visibleCodes = pagination.visibleItems.map((record) => record.serverCode);
  const allVisibleSelected = visibleCodes.length > 0
    && visibleCodes.every((serverCode) => selectedCodes.has(serverCode));
  const someVisibleSelected = visibleCodes.some((serverCode) => selectedCodes.has(serverCode));
  const selectionBusy = batchBusy !== null || rowBusyCode !== "" || verifyingCode !== "";
  const enabledSelectedCount = selectedRecords.filter((record) => record.enabled).length;
  const confirmationPending = pendingConfirmation !== null && (
    pendingConfirmation.scope === "batch"
      ? batchBusy === pendingConfirmation.action
      : rowBusyCode === pendingConfirmation.records[0]?.serverCode
  );
  const openMenuRow = openRowMenu
    ? records.find((record) => record.serverCode === openRowMenu.serverCode) ?? null
    : null;
  const confirmationCount = pendingConfirmation?.records.length ?? 0;
  const confirmationTitle = pendingConfirmation
    ? pendingConfirmation.action === "disable"
      ? pendingConfirmation.scope === "batch"
        ? pageT("table.confirm.disableBatchTitle", "Disable selected MCP servers?")
        : pageT(
          "table.confirm.disableTitle",
          "Disable {{name}}?",
          { name: pendingConfirmation.records[0]?.name ?? "" },
        )
      : pendingConfirmation.scope === "batch"
        ? pageT("table.confirm.deleteBatchTitle", "Delete selected MCP servers?")
        : pageT(
          "table.confirm.deleteTitle",
          "Delete {{name}}?",
          { name: pendingConfirmation.records[0]?.name ?? "" },
        )
    : "";
  const confirmationDescription = pendingConfirmation
    ? pendingConfirmation.action === "disable"
      ? pendingConfirmation.scope === "batch"
        ? pageT(
          "table.confirm.disableBatchDescription",
          "This disables the {{count}} selected MCP servers for new runs and disconnects their active connections.",
          { count: confirmationCount },
        )
        : pageT(
          "table.confirm.disableDescription",
          "This server will no longer be used for new runs, and its active connections will be disconnected.",
        )
      : pendingConfirmation.scope === "batch"
        ? pageT(
          "table.confirm.deleteBatchDescription",
          "This permanently deletes the {{count}} selected MCP servers with their policies and authorizations. This cannot be undone.",
          { count: confirmationCount },
        )
        : pageT(
          "table.confirm.deleteDescription",
          "This permanently deletes this MCP server with its policies and authorizations. This cannot be undone.",
        )
    : "";

  async function refreshPage(silent = false) {
    if (!silent) setLoading(true);
    try {
      const [nextGateway, nextRecords] = dataSource === "api"
        ? await Promise.all([
          fetchPlatformMcpGateway(),
          fetchPlatformMcpServers({
            search,
          }),
        ])
        : await Promise.all([
          Promise.resolve(getPlatformMcpGatewayMock()),
          Promise.resolve(listPlatformMcpServersMock({
            search,
          })),
        ]);
      setGateway(nextGateway);
      setRecords(nextRecords);
      setSelectedCodes((current) => {
        const availableCodes = new Set(nextRecords.map((record) => record.serverCode));
        const next = new Set([...current].filter((serverCode) => availableCodes.has(serverCode)));
        return next.size === current.size ? current : next;
      });
    } catch (error) {
      if (!silent) {
        toast.error(error instanceof Error ? error.message : pageT("errors.load", "Platform MCP settings could not be loaded"));
      }
    } finally {
      if (!silent) setLoading(false);
    }
  }

  useEffect(() => {
    void refreshPage();
  }, [dataSource, search]);

  useEffect(() => {
    if (dataSource !== "api") return undefined;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        void refreshPage(true);
      }
    }, 15_000);
    return () => window.clearInterval(timer);
  }, [dataSource, search]);

  useEffect(() => {
    setSelectedCodes(new Set());
    setOpenRowMenu(null);
  }, [healthFilter, search, stateFilter]);

  useEffect(() => {
    if (!openRowMenu) return undefined;

    const handleDocumentClick = (event: MouseEvent) => {
      const target = event.target as Node;
      if (rowMenuRef.current?.contains(target)) return;
      if (openRowMenu.triggerElement.contains(target)) return;
      setOpenRowMenu(null);
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpenRowMenu(null);
    };

    document.addEventListener("click", handleDocumentClick);
    document.addEventListener("keydown", handleKeyDown);

    return () => {
      document.removeEventListener("click", handleDocumentClick);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [openRowMenu]);

  function toggleRowMenu(row: PlatformMcpServerRecord, trigger: HTMLButtonElement) {
    if (batchBusy !== null || rowBusyCode === row.serverCode) return;
    if (openRowMenu?.serverCode === row.serverCode) {
      setOpenRowMenu(null);
      return;
    }

    const menuWidth = 176;
    const estimatedMenuHeight = 224;
    const rect = trigger.getBoundingClientRect();
    const left = Math.min(Math.max(12, rect.right - menuWidth), window.innerWidth - menuWidth - 12);
    const top = Math.min(Math.max(12, rect.bottom + 8), window.innerHeight - estimatedMenuHeight - 12);

    setOpenRowMenu({
      left,
      serverCode: row.serverCode,
      top,
      triggerElement: trigger,
    });
  }

  function toggleRowSelection(serverCode: string) {
    if (selectionBusy) return;
    setSelectedCodes((current) => {
      const next = new Set(current);
      if (next.has(serverCode)) {
        next.delete(serverCode);
      } else {
        next.add(serverCode);
      }
      return next;
    });
  }

  function toggleVisibleSelection() {
    if (selectionBusy || visibleCodes.length === 0) return;
    setSelectedCodes((current) => {
      const next = new Set(current);
      if (visibleCodes.every((serverCode) => current.has(serverCode))) {
        visibleCodes.forEach((serverCode) => next.delete(serverCode));
      } else {
        visibleCodes.forEach((serverCode) => next.add(serverCode));
      }
      return next;
    });
  }

  async function handleVariablesEndpointToggle(nextEnabled: boolean) {
    if (!gateway || savingModules) return;
    setSavingModules(true);
    try {
      const updated = dataSource === "api"
        ? await updatePlatformMcpGateway({
          gatewayEnabled: true,
          variablesEndpointEnabled: nextEnabled,
        })
        : updatePlatformMcpGatewayMock({
          gatewayEnabled: true,
          variablesEndpointEnabled: nextEnabled,
        });
      setGateway(updated);
      toast.success(pageT("messages.gatewaySaved", "Module settings saved"));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : pageT("errors.gateway", "Module settings could not be updated"));
    } finally {
      setSavingModules(false);
    }
  }

  async function handleVerify(row: PlatformMcpServerRecord) {
    if (
      batchBusy !== null
      || rowBusyCode === row.serverCode
      || verifyInFlightRef.current === row.serverCode
    ) return;
    verifyInFlightRef.current = row.serverCode;
    setVerifyingCode(row.serverCode);
    setRowBusyCode(row.serverCode);
    setOpenRowMenu(null);
    try {
      const verified = dataSource === "api"
        ? await verifyPlatformMcpServer(row.serverCode)
        : verifyPlatformMcpServerMock(row.serverCode);
      setRecords((current) =>
        current.map((record) => record.serverCode === verified.serverCode ? verified : record)
      );
      toast.success(pageT("messages.verified", "{{name}} verified", { name: verified.name }));
      await refreshPage();
      setRecords((current) =>
        current.map((record) => record.serverCode === verified.serverCode ? verified : record)
      );
    } catch (error) {
      toast.error(error instanceof Error ? error.message : pageT("errors.verify", "Verify failed"));
      await refreshPage();
    } finally {
      verifyInFlightRef.current = null;
      setVerifyingCode("");
      setRowBusyCode("");
    }
  }

  async function handleToggleEnabled(row: PlatformMcpServerRecord) {
    if (batchBusy !== null || rowBusyCode === row.serverCode) return;
    setRowBusyCode(row.serverCode);
    setOpenRowMenu(null);

    try {
      const updated = dataSource === "api"
        ? (row.enabled
          ? await disablePlatformMcpServer(row.serverCode)
          : await enablePlatformMcpServer(row.serverCode))
        : (row.enabled
          ? disablePlatformMcpServerMock(row.serverCode)
          : enablePlatformMcpServerMock(row.serverCode));
      toast.success(pageT(
        "messages.toggleStatus",
        "{{name}} {{status}}",
        {
          name: updated.name,
          status: updated.enabled ? pageT("status.enabledLower", "enabled") : pageT("status.disabledLower", "disabled"),
        },
      ));
      await refreshPage();
    } catch (error) {
      toast.error(error instanceof Error ? error.message : pageT("errors.toggle", "Status update failed"));
    } finally {
      setRowBusyCode("");
      setPendingConfirmation(null);
    }
  }

  async function handleDelete(row: PlatformMcpServerRecord) {
    if (batchBusy !== null || rowBusyCode === row.serverCode) return;
    setRowBusyCode(row.serverCode);
    setOpenRowMenu(null);

    try {
      if (dataSource === "api") {
        await deletePlatformMcpServer(row.serverCode);
      } else {
        deletePlatformMcpServerMock(row.serverCode);
      }
      toast.success(pageT("messages.deleted", "{{name}} deleted", { name: row.name }));
      await refreshPage();
    } catch (error) {
      toast.error(error instanceof Error ? error.message : pageT("errors.delete", "Platform MCP server could not be deleted"));
    } finally {
      setRowBusyCode("");
      setPendingConfirmation(null);
    }
  }

  async function handleBatchVerify() {
    if (
      batchInFlightRef.current
      || selectionBusy
      || selectedRecords.length === 0
    ) return;

    const targets = [...selectedRecords];
    batchInFlightRef.current = true;
    setBatchBusy("verify");
    setBatchTotal(targets.length);
    setBatchVerifyingCodes(new Set(targets.map((record) => record.serverCode)));
    setOpenRowMenu(null);

    try {
      const results = await Promise.allSettled(targets.map(async (row) => (
        dataSource === "api"
          ? verifyPlatformMcpServer(row.serverCode)
          : verifyPlatformMcpServerMock(row.serverCode)
      )));
      const failedCodes = new Set<string>();
      results.forEach((result, index) => {
        if (result.status === "rejected") failedCodes.add(targets[index].serverCode);
      });
      const failed = failedCodes.size;
      const succeeded = targets.length - failed;
      setSelectedCodes(failedCodes);
      if (failed === 0) {
        toast.success(pageT(
          "table.batch.verified",
          "Verified {{count}} MCP servers",
          { count: succeeded },
        ));
      } else if (succeeded === 0) {
        toast.error(pageT(
          "table.batch.failed",
          "Batch operation failed: {{count}} MCP servers could not be completed",
          { count: failed },
        ));
      } else {
        toast.error(pageT(
          "table.batch.partial",
          "Batch operation finished: {{succeeded}} succeeded, {{failed}} failed",
          { failed, succeeded },
        ));
      }
      await refreshPage();
    } finally {
      batchInFlightRef.current = false;
      setBatchBusy(null);
      setBatchTotal(0);
      setBatchVerifyingCodes(new Set());
    }
  }

  async function handleBatchDisable(targets: PlatformMcpServerRecord[]) {
    if (
      batchInFlightRef.current
      || selectionBusy
      || targets.length === 0
    ) return;

    batchInFlightRef.current = true;
    setBatchBusy("disable");
    setBatchTotal(targets.length);
    setOpenRowMenu(null);

    try {
      const results = await Promise.allSettled(targets.map(async (row) => (
        dataSource === "api"
          ? disablePlatformMcpServer(row.serverCode)
          : disablePlatformMcpServerMock(row.serverCode)
      )));
      const failedCodes = new Set<string>();
      results.forEach((result, index) => {
        if (result.status === "rejected") failedCodes.add(targets[index].serverCode);
      });
      const failed = failedCodes.size;
      const succeeded = targets.length - failed;
      setSelectedCodes(failedCodes);
      if (failed === 0) {
        toast.success(pageT(
          "table.batch.disabled",
          "Disabled {{count}} MCP servers",
          { count: succeeded },
        ));
      } else if (succeeded === 0) {
        toast.error(pageT(
          "table.batch.failed",
          "Batch operation failed: {{count}} MCP servers could not be completed",
          { count: failed },
        ));
      } else {
        toast.error(pageT(
          "table.batch.partial",
          "Batch operation finished: {{succeeded}} succeeded, {{failed}} failed",
          { failed, succeeded },
        ));
      }
      await refreshPage();
    } finally {
      batchInFlightRef.current = false;
      setBatchBusy(null);
      setBatchTotal(0);
      setPendingConfirmation(null);
    }
  }

  async function handleBatchDelete(targets: PlatformMcpServerRecord[]) {
    if (
      batchInFlightRef.current
      || selectionBusy
      || targets.length === 0
    ) return;

    batchInFlightRef.current = true;
    setBatchBusy("delete");
    setBatchTotal(targets.length);
    setOpenRowMenu(null);

    try {
      const results = await Promise.allSettled(targets.map(async (row) => (
        dataSource === "api"
          ? deletePlatformMcpServer(row.serverCode)
          : deletePlatformMcpServerMock(row.serverCode)
      )));
      const failedCodes = new Set<string>();
      results.forEach((result, index) => {
        if (result.status === "rejected") failedCodes.add(targets[index].serverCode);
      });
      const failed = failedCodes.size;
      const succeeded = targets.length - failed;
      setSelectedCodes(failedCodes);
      if (failed === 0) {
        toast.success(pageT(
          "table.batch.deleted",
          "Deleted {{count}} MCP servers",
          { count: succeeded },
        ));
      } else if (succeeded === 0) {
        toast.error(pageT(
          "table.batch.failed",
          "Batch operation failed: {{count}} MCP servers could not be completed",
          { count: failed },
        ));
      } else {
        toast.error(pageT(
          "table.batch.partial",
          "Batch operation finished: {{succeeded}} succeeded, {{failed}} failed",
          { failed, succeeded },
        ));
      }
      await refreshPage();
    } finally {
      batchInFlightRef.current = false;
      setBatchBusy(null);
      setBatchTotal(0);
      setPendingConfirmation(null);
    }
  }

  function confirmPendingAction() {
    if (!pendingConfirmation || confirmationPending) return;
    const { action, scope, records: targets } = pendingConfirmation;
    if (scope === "batch") {
      if (action === "disable") {
        void handleBatchDisable(targets);
      } else {
        void handleBatchDelete(targets);
      }
      return;
    }
    const target = targets[0];
    if (!target) return;
    if (action === "disable") {
      void handleToggleEnabled(target);
    } else {
      void handleDelete(target);
    }
  }

  return (
    <>
      <PageHeader
        title={pageT("title", "Platform MCP Servers")}
        actions={(
          <>
            <Button variant="secondary" disabled={loading || batchBusy !== null} aria-busy={loading} onClick={() => void refreshPage()}>

              {loading ? pageT("actions.refreshing", "Refreshing...") : pageT("actions.refresh", "Refresh")}
            </Button>
            <Button onClick={() => navigate("/settings/mcp-servers/new")}>

              {pageT("actions.new", "New")}
            </Button>
          </>
        )}
      />

      <div className="space-y-5">
        <SurfaceCard className="space-y-4">
          <div className="flex items-center justify-between gap-3">
            <h2
              className="cursor-help text-lg font-semibold"
              title={pageT("gateway.description", "Manage platform-internal MCP modules exposed through the gateway.")}
            >
              {pageT("gateway.title", "Internal modules")}
            </h2>
            <p className="text-xs text-[var(--color-on-surface-variant)]">
              {gateway ? pageT("gateway.updatedAt", "Updated {{value}}", {
                value: formatDateTime(gateway.updatedAt, { dateStyle: "medium", timeStyle: "short" }),
              }) : ""}
            </p>
          </div>

          {gateway ? (
            <div className="grid gap-4">
              <ModuleSwitchRow
                checked={gateway.variablesEndpointEnabled}
                disabled={savingModules}
                label={pageT("gateway.variablesEndpointEnabled", "Public variables  /mcp/variables")}
                onToggle={(checked) => void handleVariablesEndpointToggle(checked)}
              />
            </div>
          ) : null}
        </SurfaceCard>

        <DataTable<PlatformMcpServerRecord>
          tableClassName="table-fixed min-w-[900px]"
          title={pageT("table.title", "Platform registry")}
          rows={pagination.visibleItems}
          rowKey={(row) => row.serverCode}
          onRowClick={(row) => navigate(`/settings/mcp-servers/detail?serverCode=${encodeURIComponent(row.serverCode)}`)}
          pagination={<TablePagination itemLabel={pageT("table.itemLabel", "servers")} {...pagination.paginationProps} />}
          toolbar={(
            <>
              <SearchField
                ariaLabel={pageT("table.searchAria", "Search MCP servers")}
                className="min-w-0 grow basis-full sm:basis-0 sm:max-w-[360px]"
                disabled={batchBusy !== null}
                placeholder={pageT("table.searchPlaceholder", "Search MCP servers...")}
                value={search}
                onChange={setSearch}
              />
              <SelectInput
                aria-label={pageT("table.state.aria", "Filter MCP servers by state")}
                className="w-full sm:w-40"
                disabled={batchBusy !== null}
                value={stateFilter}
                onValueChange={(event) => setStateFilter(event as StateFilter)}
              >
                <SelectItem value="all">{pageT("table.state.all", "All states")}</SelectItem>
                <SelectItem value="enabled">{pageT("table.status.enabled", "Enabled")}</SelectItem>
                <SelectItem value="disabled">{pageT("table.status.disabled", "Disabled")}</SelectItem>
              </SelectInput>
              <SelectInput
                aria-label={pageT("table.health.aria", "Filter MCP servers by health status")}
                className="w-full sm:w-48"
                disabled={batchBusy !== null}
                value={healthFilter}
                onValueChange={(event) => setHealthFilter(event as HealthFilter)}
              >
                <SelectItem value="all">{pageT("table.health.all", "All health statuses")}</SelectItem>
                <SelectItem value="healthy">{pageT("table.status.healthy", "Healthy")}</SelectItem>
                <SelectItem value="unhealthy">{pageT("table.status.unhealthy", "Unhealthy")}</SelectItem>
                <SelectItem value="never_checked">{pageT("table.status.neverChecked", "Never checked")}</SelectItem>
              </SelectInput>
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={(
                    <Button
                      type="button"
                      size="icon"
                      variant="outline"
                      className="size-9 shrink-0"
                      aria-label={pageT("table.batch.options", "Batch options")}
                      disabled={batchBusy !== null}
                      onClick={() => setOpenRowMenu(null)}
                    >
                      {batchBusy !== null ? (
                        <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
                      ) : (
                        <MoreVertical size={16} aria-hidden="true" />
                      )}
                    </Button>
                  )}
                />
                <DropdownMenuContent align="end" className="w-52">
                  <DropdownMenuGroup>
                    <DropdownMenuLabel className="flex items-center justify-between gap-3 px-2 py-1.5">
                      <span>{pageT("table.batch.options", "Batch options")}</span>
                      <span className="text-[11px] font-normal text-[var(--color-on-surface-variant)]">
                        {pageT("table.batch.selected", "{{count}} selected", { count: selectedCodes.size })}
                      </span>
                    </DropdownMenuLabel>
                  </DropdownMenuGroup>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    disabled={selectionBusy || selectedRecords.length === 0}
                    onClick={() => void handleBatchVerify()}
                  >
                    {pageT("table.batch.verify", "Verify")}
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    variant="destructive"
                    disabled={selectionBusy || enabledSelectedCount === 0}
                    onClick={() => {
                      const targets = selectedRecords.filter((record) => record.enabled);
                      if (targets.length > 0) {
                        setPendingConfirmation({
                          action: "disable",
                          scope: "batch",
                          records: targets,
                        });
                      }
                    }}
                  >
                    {pageT("table.batch.disable", "Disable")}
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    variant="destructive"
                    disabled={selectionBusy || selectedRecords.length === 0}
                    onClick={() => {
                      if (selectedRecords.length > 0) {
                        setPendingConfirmation({
                          action: "delete",
                          scope: "batch",
                          records: [...selectedRecords],
                        });
                      }
                    }}
                  >
                    {pageT("table.batch.delete", "Delete")}
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              {batchBusy !== null ? (
                <span
                  role="status"
                  aria-live="polite"
                  aria-busy="true"
                  className="inline-flex items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]"
                >
                  <LoaderCircle
                    size={14}
                    aria-hidden="true"
                    className="animate-spin motion-reduce:animate-none"
                  />
                  {batchStatusText}
                </span>
              ) : null}
            </>
          )}
          emptyState={pageT("table.empty", "No MCP servers match the current filters.")}
          columns={[
            {
              id: "selection",
              width: "3rem",
              headerClassName: "w-12 px-3",
              cellClassName: "w-12 px-3",
              header: (
                <TableSelectionCheckbox
                  checked={allVisibleSelected}
                  indeterminate={!allVisibleSelected && someVisibleSelected}
                  disabled={selectionBusy || pagination.visibleItems.length === 0}
                  label={pageT("table.selection.allPage", "Select all MCP servers on this page")}
                  onChange={toggleVisibleSelection}
                />
              ),
              render: (row) => (
                <TableSelectionCheckbox
                  checked={selectedCodes.has(row.serverCode)}
                  disabled={selectionBusy}
                  label={pageT("table.selection.row", "Select {{name}}", { name: row.name })}
                  onChange={() => toggleRowSelection(row.serverCode)}
                />
              ),
            },
            {
              id: "server",
              header: pageT("table.columns.server", "Server"),
              width: "23%",
              cellClassName: "overflow-hidden",
              render: (row) => (
                <div className="min-w-0">
                  <p className="truncate font-medium text-[var(--color-on-surface)]" title={row.name}>{row.name}</p>
                  <p className="mt-1 truncate font-mono text-[12px] text-[var(--color-on-surface-variant)]" title={row.serverCode}>{row.serverCode}</p>
                  {row.description ? (
                    <p className="mt-1 truncate text-[13px] text-[var(--color-on-surface-variant)]" title={row.description}>{row.description}</p>
                  ) : null}
                </div>
              ),
            },
            {
              id: "transport",
              header: pageT("table.columns.transport", "Transport"),
              width: "13%",
              render: (row) => (
                <Badge variant="info">
                  {transportLabel(row.transportKind)}
                </Badge>
              ),
            },
            {
              id: "endpoint",
              header: pageT("table.columns.endpoint", "Endpoint"),
              width: "23%",
              render: (row) => (
                <span className="block max-w-full truncate font-mono text-[13px] text-[var(--color-on-surface-variant)]" title={formatPlatformMcpEndpoint(row)}>
                  {formatPlatformMcpEndpoint(row)}
                </span>
              ),
            },
            {
              id: "health",
              header: pageT("table.columns.health", "Health"),
              width: "15%",
              render: (row) => {
                if (verifyingCode === row.serverCode || batchVerifyingCodes.has(row.serverCode)) {
                  return (
                    <span
                      role="status"
                      aria-live="polite"
                      aria-busy="true"
                      className="inline-flex items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]"
                    >
                      <LoaderCircle
                        size={14}
                        aria-hidden="true"
                        className="animate-spin motion-reduce:animate-none"
                      />
                      {t("pages:mcp.actions.verifying", { defaultValue: "Verifying..." })}
                    </span>
                  );
                }
                const readiness = row.authReadiness;
                if (hasPendingMcpAuthReadiness(readiness)) {
                  const action = readinessAction(readiness);
                  return (
                    <div className="flex flex-col items-start gap-1.5">
                      <Badge
                        variant={mcpAuthReadinessTone(readiness.status)}
                        title={readiness.message ?? undefined}
                        className="h-auto max-w-full whitespace-normal text-left"
                      >
                        {mcpAuthReadinessLabel(readiness.status, t)}
                      </Badge>
                      <Button
                        size="xs"
                        variant="outline"
                        onClick={(event) => {
                          event.stopPropagation();
                          navigate(action.href);
                        }}
                      >
                        {mcpAuthReadinessActionLabel(readiness, t)}
                      </Button>
                    </div>
                  );
                }
                return (
                  <div>
                    <Badge variant={platformMcpServerStateTone(row.lastHealthStatus)}>
                      {healthLabel(row.lastHealthStatus)}
                    </Badge>
                  </div>
                );
              },
            },
            {
              id: "state",
              header: pageT("table.columns.state", "State"),
              width: "10%",
              render: (row) => (
                <Badge variant={platformMcpServerEnabledTone(row.enabled)}>
                  {row.enabled ? pageT("status.enabled", "Enabled") : pageT("status.disabled", "Disabled")}
                </Badge>
              ),
            },
            {
              align: "right",
              header: pageT("table.columns.actions", "Actions"),
              headerClassName: "w-24",
              id: "actions",
              width: "10%",
              render: (row) => {
                const isMenuOpen = openRowMenu?.serverCode === row.serverCode;
                const isRowBusy = rowBusyCode === row.serverCode;
                const isBusy = isRowBusy || batchBusy !== null;

                return (
                  <div className="flex justify-end">
                    <Button
                      size="icon"
                      variant="ghost"
                      aria-label={pageT("table.actions.open", "Open actions for {{name}}", { name: row.name })}
                      aria-expanded={isMenuOpen}
                      aria-busy={isRowBusy}
                      disabled={isBusy}
                      onClick={(event) => {
                        event.stopPropagation();
                        toggleRowMenu(row, event.currentTarget);
                      }}
                    >
                      {isRowBusy ? (
                        <LoaderCircle
                          size={16}
                          aria-hidden="true"
                          className="animate-spin motion-reduce:animate-none"
                        />
                      ) : (
                        <MoreHorizontal size={16} aria-hidden="true" />
                      )}
                    </Button>
                  </div>
                );
              },
            },
          ]}
        />
      </div>

      {openRowMenu && openMenuRow
        ? createPortal(
          <div
            ref={rowMenuRef}
            className="fixed z-50 w-44 rounded-xl border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] p-2 shadow-[0_18px_36px_rgba(15,23,42,0.16)]"
            style={{ left: openRowMenu.left, top: openRowMenu.top }}
          >
            <button
              className="flex w-full items-center gap-[12px] rounded-lg px-3 py-2 text-sm text-[var(--color-on-surface)] hover:bg-[var(--color-hover-surface)]"
              type="button"
              onClick={() => {
                setOpenRowMenu(null);
                navigate(`/settings/mcp-servers/edit?serverCode=${encodeURIComponent(openMenuRow.serverCode)}`);
              }}
            >

              {pageT("table.actions.edit", "Edit")}
            </button>
            <button
              className="flex w-full items-center gap-[12px] rounded-lg px-3 py-2 text-sm text-[var(--color-on-surface)] hover:bg-[var(--color-hover-surface)]"
              type="button"
              onClick={() => void handleVerify(openMenuRow)}
            >

              {pageT("table.actions.verify", "Verify")}
            </button>
            <button
              className="flex w-full items-center gap-[12px] rounded-lg px-3 py-2 text-sm text-[var(--color-on-surface)] hover:bg-[var(--color-hover-surface)]"
              type="button"
              onClick={() => {
                setOpenRowMenu(null);
                if (openMenuRow.enabled) {
                  setPendingConfirmation({
                    action: "disable",
                    scope: "single",
                    records: [openMenuRow],
                  });
                } else {
                  void handleToggleEnabled(openMenuRow);
                }
              }}
            >

              {openMenuRow.enabled ? pageT("table.actions.disable", "Disable") : pageT("table.actions.enable", "Enable")}
            </button>
            <button
              className="flex w-full items-center gap-[12px] rounded-lg px-3 py-2 text-sm text-[var(--color-error)] hover:bg-[var(--color-error-container)]"
              type="button"
              onClick={() => {
                setOpenRowMenu(null);
                setPendingConfirmation({
                  action: "delete",
                  scope: "single",
                  records: [openMenuRow],
                });
              }}
            >

              {pageT("table.actions.delete", "Delete")}
            </button>
          </div>,
          document.body,
        )
        : null}

      <ConfirmDialog
        open={pendingConfirmation !== null}
        title={confirmationTitle}
        description={confirmationDescription}
        cancelText={pageT("table.batch.cancel", "Cancel")}
        confirmText={pendingConfirmation?.action === "disable"
          ? pageT("table.actions.disable", "Disable")
          : pageT("table.actions.delete", "Delete")}
        pendingText={pendingConfirmation?.action === "disable"
          ? pageT("table.confirm.disabling", "Disabling...")
          : pageT("table.confirm.deleting", "Deleting...")}
        pending={confirmationPending}
        onCancel={() => {
          if (!confirmationPending) setPendingConfirmation(null);
        }}
        onConfirm={confirmPendingAction}
      >
        <p
          role="note"
          className="mt-3 rounded-md border border-[var(--color-warning)]/30 bg-[var(--color-warning-container,var(--color-surface-container))] px-3 py-2 text-xs text-[var(--color-on-warning-container,var(--color-on-surface))]"
        >
          {pageT(
            "table.confirm.impactWarning",
            "This operation disconnects active MCP connections and may affect agents that are currently running.",
          )}
        </p>
      </ConfirmDialog>
    </>
  );
}

function TableSelectionCheckbox({
  checked,
  disabled = false,
  indeterminate = false,
  label,
  onChange,
}: {
  checked: boolean;
  disabled?: boolean;
  indeterminate?: boolean;
  label: string;
  onChange: (event: ChangeEvent<HTMLInputElement>) => void;
}) {
  const ref = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (ref.current) ref.current.indeterminate = indeterminate;
  }, [indeterminate]);

  return (
    <span
      className="inline-flex"
      data-table-selection="true"
      onClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <input
        ref={ref}
        aria-label={label}
        checked={checked}
        className="size-4 cursor-pointer accent-[var(--color-primary)] disabled:cursor-not-allowed"
        disabled={disabled}
        type="checkbox"
        onChange={onChange}
      />
    </span>
  );
}

function ModuleSwitchRow({
  checked,
  description,
  disabled,
  label,
  onToggle,
}: {
  checked: boolean;
  description?: string;
  disabled: boolean;
  label: string;
  onToggle: (checked: boolean) => void;
}) {
  return (
    <div className="rounded-2xl border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-lowest)] p-4">
      <div className="flex items-center justify-between gap-3">
        <div className="space-y-1">
          <p className="text-sm font-medium text-[var(--color-on-surface)]">{label}</p>
          {description ? (
            <p className="text-[13px] text-[var(--color-on-surface-variant)]">{description}</p>
          ) : null}
        </div>
        <ToggleSwitch
          checked={checked}
          disabled={disabled}
          ariaLabel={label}
          onCheckedChange={onToggle}
        />
      </div>
    </div>
  );
}
