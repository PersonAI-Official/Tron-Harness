import { Eye, MoreHorizontal } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router";

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SelectItem } from "@/components/ui/select";

import { Button } from "@/components/ui/button";
import {
  DataTable as TanStackDataTable,
  TablePagination as TanStackTablePagination,
  type TableColumnDef,
  useServerTable,
} from "@/components/table";
import {
  QuickResourceUploadDialog,
  type QuickResourceCreateCommand,
} from "@/domain/resource/features/quick-upload";
import { ResourceFilePreviewDialog } from "@/domain/resource/components/ResourceFilePreviewDialog";
import {
  createResource,
  deleteResource,
  fromResourceKindCode,
} from "@/domain/resource/api";
import { resourceFileKinds } from "@/domain/resource/constants";
import {
  queryResourcePage,
  useSettingsResourceScope,
} from "@/domain/resource/hooks";
import {
  createMockQuickResource,
  deleteMockResource,
} from "@/domain/resource/mock";
import type {
  QuickResourceUploadHandoffPayload,
  ResourceKind,
  ResourceRecord,
  ResourceSourceKind,
} from "@/domain/resource/model";
import { useQuickResourceUploadHandoffStore } from "@/domain/resource/model";
import { SelectInput } from "@/components/forms";
import { SearchField } from "@/components/search-field";
import {
  useLocaleFormatters,
  useWorkspaceSpaces,
} from "@/shared";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { useToast } from "@/components/ui/toast";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { Badge } from "@/components/ui/badge";

const allResourceKinds: ResourceKind[] = [
  "FILE",
  "IMAGE",
  "PDF",
];

function formatByteSize(byteSize: number) {
  if (byteSize < 1024) return `${byteSize} B`;
  if (byteSize < 1024 * 1024) return `${(byteSize / 1024).toFixed(1)} KB`;
  return `${(byteSize / (1024 * 1024)).toFixed(1)} MB`;
}

export function ResourcesPage() {
  const { t } = useTranslation(["pages", "common"]);
  const toast = useToast();
  const location = useLocation();
  const navigate = useNavigate();
  const { formatDateTime } = useLocaleFormatters();
  const { selectedPrimarySpace, selectedSecondarySpace } = useWorkspaceSpaces();
  const consoleWorkspace = selectedSecondarySpace ?? selectedPrimarySpace;
  const settingsScope = useSettingsResourceScope();
  const activeWorkspace = settingsScope.isSettings
    ? settingsScope.workspaceCode
      ? {
          workspaceCode: settingsScope.workspaceCode,
          name: settingsScope.workspaceName,
        }
      : undefined
    : consoleWorkspace;
  const isFileManagement = location.pathname.startsWith(
    "/resource-management/files",
  );
  const isPlatformResources = settingsScope.isSettings;
  const basePath = settingsScope.isSettings
    ? "/settings/resources"
    : isFileManagement
    ? "/resource-management/files"
    : "/resources";
  const activeWorkspaceCode = activeWorkspace?.workspaceCode ?? "";
  const activeWorkspaceName = activeWorkspace?.name ?? "";
  const isApi = getServiceDataSource("resource") === "api";
  const [query, setQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<string>("ALL");
  const [categoryFilter, setCategoryFilter] = useState<string>("ALL");
  const [availableCategories, setAvailableCategories] = useState<string[]>([]);
  const [contextFilter, setContextFilter] = useState<
    ResourceSourceKind | "ALL"
  >("ALL");
  const [quickUploadOpen, setQuickUploadOpen] = useState(false);
  const [previewTarget, setPreviewTarget] = useState<ResourceRecord | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ResourceRecord | null>(null);
  const [deleting, setDeleting] = useState(false);
  const kindOptions = isFileManagement ? resourceFileKinds : allResourceKinds;
  const categoryOptions = useMemo(() => {
    if (categoryFilter === "ALL" || availableCategories.includes(categoryFilter)) {
      return availableCategories;
    }
    return [categoryFilter, ...availableCategories];
  }, [availableCategories, categoryFilter]);
  const resourceQueryParams = useMemo(
    () => ({
      category: categoryFilter === "ALL" ? null : categoryFilter,
      context: isPlatformResources ? "ALL" : contextFilter,
      kinds:
        kindFilter === "ALL"
          ? isFileManagement
            ? resourceFileKinds
            : []
          : [kindFilter as ResourceKind],
      search: query,
      workspaceCode: activeWorkspaceCode || null,
      workspaceName: activeWorkspaceName,
    }),
    [
      activeWorkspaceCode,
      activeWorkspaceName,
      categoryFilter,
      contextFilter,
      isFileManagement,
      isPlatformResources,
      kindFilter,
      query,
    ],
  );

  const pageT = (key: string, options?: Record<string, unknown>) =>
    t(`pages:resources.${key}`, options);

  const columns = useMemo<TableColumnDef<ResourceRecord>[]>(
    () => [
      {
        accessorKey: "name",
        cell: ({ row }) => {
          const description = row.original.description.trim();
          return (
            <div className="min-w-0">
              <p
                className="truncate font-medium text-[var(--color-on-surface)]"
                title={row.original.name}
              >
                {row.original.name}
              </p>
              {description ? (
                <p
                  className="mt-1 truncate text-[12px] text-[var(--color-on-surface-variant)]"
                  title={description}
                >
                  {description}
                </p>
              ) : null}
            </div>
          );
        },
        header: pageT("columns.resource"),
        id: "resource",
        meta: {
          cellClassName: "px-4 py-2.5 max-sm:w-[54%] max-sm:px-3",
          headerClassName: "px-4 max-sm:w-[54%] max-sm:px-3",
        },
      },
      {
        cell: ({ row }) => {
          const category = row.original.category.trim();
          return category ? (
            <Badge className="max-w-full truncate" title={category} variant="secondary">
              {category}
            </Badge>
          ) : (
            <span className="text-[12px] text-[var(--color-on-surface-variant)]">—</span>
          );
        },
        header: pageT("columns.category"),
        id: "category",
        meta: {
          cellClassName: "hidden px-4 py-2.5 md:table-cell",
          colClassName: "hidden md:table-column",
          headerClassName: "hidden whitespace-nowrap px-4 md:table-cell",
          width: "116px",
        },
      },
      {
        cell: ({ row }) => {
          const { provenance } = row.original;
          const producerLabel = provenance.producerKind === "AGENT"
            ? provenance.agentName || provenance.agentCode || pageT("provenance.agent")
            : provenance.producerKind === "SYSTEM"
            ? pageT("provenance.system")
            : pageT("provenance.manual");
          const contextParts = [
            provenance.projectName || provenance.projectCode
              ? pageT("provenance.topic", {
                  name: provenance.projectName || provenance.projectCode,
                })
              : null,
            provenance.directoryName || provenance.directoryCode
              ? pageT("provenance.workspace", {
                  name: provenance.directoryName || provenance.directoryCode,
                })
              : null,
          ].filter((part): part is string => Boolean(part));
          const contextLine = contextParts.join(" · ");

          return (
            <div className="min-w-0">
              <p
                className="truncate text-[13px] text-[var(--color-on-surface)]"
                title={producerLabel}
              >
                {producerLabel}
              </p>
              {contextLine ? (
                <p
                  className="mt-1 truncate text-[12px] text-[var(--color-on-surface-variant)]"
                  title={contextLine}
                >
                  {contextLine}
                </p>
              ) : null}
            </div>
          );
        },
        header: pageT("columns.producedBy"),
        id: "producedBy",
        meta: {
          cellClassName: "hidden px-4 py-2.5 md:table-cell",
          colClassName: "hidden md:table-column",
          headerClassName: "hidden whitespace-nowrap px-4 md:table-cell",
          width: "172px",
        },
      },
      {
        cell: ({ row }) => (
          <Badge variant="outline">
            {pageT(`kind.${row.original.kind.toLowerCase()}`)}
          </Badge>
        ),
        header: pageT("columns.kind"),
        id: "kind",
        meta: {
          cellClassName: "hidden px-4 py-2.5 lg:table-cell",
          colClassName: "hidden lg:table-column",
          headerClassName: "hidden whitespace-nowrap px-4 lg:table-cell",
          width: "120px",
        },
      },
      {
        cell: ({ row }) => (
          <span className="font-mono text-[12px] text-[var(--color-on-surface-variant)]">
            {row.original.file
              ? formatByteSize(row.original.file.byteSize)
              : "—"}
          </span>
        ),
        header: pageT("columns.fileSize"),
        id: "fileSize",
        meta: {
          cellClassName: "hidden whitespace-nowrap px-4 py-2.5 sm:table-cell",
          colClassName: "hidden sm:table-column",
          headerClassName: "hidden whitespace-nowrap px-4 sm:table-cell",
          width: "96px",
        },
      },
      ...(!isPlatformResources
        ? [
            {
              cell: ({ row }: { row: { original: ResourceRecord } }) => (
                <Badge
                  variant={
                    row.original.sourceKind === "LOCAL"
                      ? "success"
                      : row.original.sourceKind === "INHERITED"
                      ? "info"
                      : row.original.sourceKind === "OVERRIDE"
                      ? "warning"
                      : "outline"
                  }
                >
                  {pageT(`source.${row.original.sourceKind.toLowerCase()}`)}
                </Badge>
              ),
              header: pageT("columns.source"),
              id: "source",
              meta: {
                cellClassName: "hidden px-4 py-2.5 lg:table-cell",
                colClassName: "hidden lg:table-column",
                headerClassName: "hidden whitespace-nowrap px-4 lg:table-cell",
                width: "104px",
              },
            } satisfies TableColumnDef<ResourceRecord>,
          ]
        : []),
      {
        cell: ({ row }) => (
          <span className="text-[12px] text-[var(--color-on-surface-variant)]">
            {formatDateTime(row.original.updatedAt, {
              day: "2-digit",
              hour: "2-digit",
              minute: "2-digit",
              month: "short",
              year: "numeric",
            })}
          </span>
        ),
        header: pageT("columns.updatedAt"),
        id: "updatedAt",
        meta: {
          align: "right" as const,
          cellClassName: "hidden whitespace-nowrap px-4 py-2.5 xl:table-cell",
          colClassName: "hidden xl:table-column",
          headerClassName: "hidden whitespace-nowrap px-4 xl:table-cell",
          width: "160px",
        },
      },
      ...(isFileManagement
        ? [
            {
              cell: ({ row }: { row: { original: ResourceRecord } }) => (
                <div className="flex items-center justify-end gap-1">
                  <Button
                    aria-label={pageT("actions.previewForResource", {
                      name: row.original.name,
                    })}
                    disabled={!row.original.file}
                    size="icon"
                    title={pageT("actions.preview")}
                    variant="ghost"
                    onClick={(event) => {
                      event.stopPropagation();
                      if (row.original.file) {
                        setPreviewTarget(row.original);
                      }
                    }}
                    onKeyDown={(event) => event.stopPropagation()}
                  >
                    <Eye aria-hidden="true" size={16} />
                  </Button>
                  <DropdownMenu>
                    <DropdownMenuTrigger
                      render={(
                        <Button
                          aria-label={pageT("actions.forResource", {
                            name: row.original.name,
                          })}
                          size="icon"
                          variant="ghost"
                          onClick={(event) => event.stopPropagation()}
                          onKeyDown={(event) => event.stopPropagation()}
                        >
                          <MoreHorizontal aria-hidden="true" size={16} />
                        </Button>
                      )}
                    />
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem
                        onClick={(event) => {
                          event.stopPropagation();
                          openResource(row.original);
                        }}
                      >
                        {pageT("actions.edit")}
                      </DropdownMenuItem>
                      {row.original.sourceKind === "LOCAL" ? (
                        <DropdownMenuItem
                          variant="destructive"
                          onClick={(event) => {
                            event.stopPropagation();
                            setDeleteTarget(row.original);
                          }}
                        >
                          {pageT("actions.delete")}
                        </DropdownMenuItem>
                      ) : null}
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              ),
              header: pageT("columns.actions"),
              id: "actions",
              meta: {
                align: "right",
                cellClassName: "whitespace-nowrap px-4 py-2.5",
                headerClassName: "whitespace-nowrap px-4",
                width: "96px",
              },
              size: 96,
            } satisfies TableColumnDef<ResourceRecord>,
          ]
        : []),
    ],
    [basePath, formatDateTime, isFileManagement, isPlatformResources, navigate, t],
  );

  const resourceTable = useServerTable({
    columns,
    enabled: Boolean(activeWorkspaceCode),
    getRowId: (row) => `${row.workspaceCode}:${row.resourceCode}`,
    params: resourceQueryParams,
    queryFn: async ({ pageIndex, pageSize, params }) => {
      const result = await queryResourcePage({
        ...params,
        current: pageIndex + 1,
        size: pageSize,
      });
      setAvailableCategories(result.categories);
      return result;
    },
    resource: "resources",
  });

  async function confirmDelete() {
    if (!deleteTarget) return;
    setDeleting(true);
    try {
      if (isApi) {
        const result = await deleteResource({
          resourceCode: deleteTarget.resourceCode,
          workspaceCode: activeWorkspaceCode,
        });
        if (!result.deleted) {
          throw new Error(pageT("messages.deleteFailed"));
        }
      } else if (
        !deleteMockResource(activeWorkspaceCode, deleteTarget.resourceCode)
      ) {
        throw new Error(pageT("messages.deleteFailed"));
      }
      toast.success(
        pageT("messages.deleted", { name: deleteTarget.name }),
      );
      setDeleteTarget(null);
      await resourceTable.refresh();
    } catch (cause) {
      toast.error(
        cause instanceof Error
          ? cause.message
          : pageT("messages.deleteFailed"),
      );
    } finally {
      setDeleting(false);
    }
  }

  function openResource(record: ResourceRecord) {
    navigate(
      `${basePath}/detail?resourceCode=${encodeURIComponent(
        record.resourceCode,
      )}`,
    );
  }

  async function createQuickResource(command: QuickResourceCreateCommand) {
    if (isApi) {
      const result = await createResource({
        allowInheritance: command.allowInheritance,
        category: command.category,
        description: command.description,
        file: command.file,
        kind: command.kind,
        name: command.name,
        resourceCode: command.resourceCode,
        workspaceCode: command.workspaceCode,
      });
      return {
        kind: fromResourceKindCode(result.kind),
        resourceCode: result.resourceCode,
      };
    }

    const created = createMockQuickResource({
      allowInheritance: command.allowInheritance,
      category: command.category,
      description: command.description,
      file: command.file,
      kind: command.kind,
      name: command.name,
      pageCount: null,
      resourceCode: command.resourceCode,
      workspaceCode: activeWorkspaceCode,
    });
    return { kind: created.kind, resourceCode: created.resourceCode };
  }

  function continueQuickResourceInEditor(
    payload: QuickResourceUploadHandoffPayload,
  ) {
    const handoffId = useQuickResourceUploadHandoffStore
      .getState()
      .put(payload);
    setQuickUploadOpen(false);
    navigate(`${basePath}/new?quickUpload=${encodeURIComponent(handoffId)}`);
  }

  function openQuickResource(result: { resourceCode: string }) {
    setQuickUploadOpen(false);
    void resourceTable.refresh();
    navigate(
      `${basePath}/detail?resourceCode=${encodeURIComponent(
        result.resourceCode,
      )}`,
    );
    toast.success(
      pageT("quickUpload.messages.created", { name: result.resourceCode }),
    );
  }

  return (
    <>
      <div>
        <TanStackDataTable<ResourceRecord>
          variant="default"
          table={resourceTable.table}
          loading={resourceTable.isLoading}
          error={resourceTable.error}
          toolbar={
            <>
              <SearchField
                ariaLabel={pageT("search.label")}
                className="w-full sm:w-64"
                placeholder={pageT("search.placeholder")}
                value={query}
                onChange={(value) => {
                  setQuery(value);
                }}
              />
              <SelectInput
                aria-label={pageT("filters.kindAria")}
                className="w-full sm:w-36"
                value={kindFilter}
                onValueChange={(value) => {
                  setKindFilter(value ?? "ALL");
                }}
              >
                <SelectItem value="ALL">
                  {pageT("filters.allKinds")}
                </SelectItem>
                {kindOptions.map((kind) => (
                  <SelectItem key={kind} value={kind}>
                    {pageT(`kind.${kind.toLowerCase()}`)}
                  </SelectItem>
                ))}
              </SelectInput>
              <SelectInput
                aria-label={pageT("filters.categoryAria")}
                className="w-full sm:w-40"
                value={categoryFilter}
                onValueChange={(value) => {
                  setCategoryFilter(value ?? "ALL");
                }}
              >
                <SelectItem value="ALL">
                  {pageT("filters.allCategories")}
                </SelectItem>
                {categoryOptions.map((category) => (
                  <SelectItem key={category} value={category}>
                    {category}
                  </SelectItem>
                ))}
              </SelectInput>
              {!isPlatformResources ? (
                <SelectInput
                  aria-label={pageT("filters.sourceAria")}
                  className="w-full sm:w-36"
                  value={contextFilter}
                  onValueChange={(value) => {
                    setContextFilter(value as ResourceSourceKind | "ALL");
                  }}
                >
                  {(["ALL", "LOCAL", "INHERITED", "OVERRIDE"] as const).map(
                    (value) => (
                      <SelectItem key={value} value={value}>
                        {value === "ALL"
                          ? pageT("filters.allSources")
                          : pageT(`source.${value.toLowerCase()}`)}
                      </SelectItem>
                    ),
                  )}
                </SelectInput>
              ) : null}
              <div className="ml-auto flex shrink-0 items-center gap-2">
                <Button
                  variant="outline"
                  onClick={() => {
                    void resourceTable.refresh();
                  }}
                >
                  {pageT("actions.refresh")}
                </Button>
                <Button
                  disabled={!activeWorkspace}
                  onClick={() => setQuickUploadOpen(true)}
                >
                  {pageT("actions.quickUpload")}
                </Button>
              </div>
            </>
          }
          pagination={
            <TanStackTablePagination
              itemLabel={pageT("pagination.itemLabel")}
              pageSizeOptions={[15, 25, 50]}
              showRange={false}
              table={resourceTable.table}
              totalItems={resourceTable.data.total}
            />
          }
          onRowClick={openResource}
          emptyState={
            activeWorkspace ? pageT("empty") : pageT("emptyWorkspace")
          }
          tableClassName="min-w-full table-fixed max-sm:w-[calc(100%-1px)] max-sm:min-w-0 max-sm:[&>colgroup]:hidden"
        />
      </div>
      {previewTarget?.file ? (
        <ResourceFilePreviewDialog
          key={`${previewTarget.workspaceCode}:${previewTarget.resourceCode}:${previewTarget.updatedAt}`}
          workspaceCode={activeWorkspaceCode || previewTarget.workspaceCode}
          resourceCode={previewTarget.resourceCode}
          fileName={previewTarget.file.fileName}
          kind={previewTarget.kind}
          revision={previewTarget.updatedAt}
          onClose={() => setPreviewTarget(null)}
        />
      ) : null}
      <ConfirmDialog
        cancelText={pageT("actions.cancel")}
        confirmText={pageT("actions.delete")}
        description={pageT("messages.deleteDescription")}
        open={deleteTarget !== null}
        pending={deleting}
        title={pageT("messages.deleteTitle", {
          name: deleteTarget?.name ?? "",
        })}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => {
          void confirmDelete();
        }}
      />
      <QuickResourceUploadDialog
        open={quickUploadOpen}
        workspaceCode={activeWorkspaceCode}
        onClose={() => setQuickUploadOpen(false)}
        onContinueInEditor={
          isFileManagement ? undefined : continueQuickResourceInEditor
        }
        onCreate={createQuickResource}
        onCreated={openQuickResource}
      />
    </>
  );
}
