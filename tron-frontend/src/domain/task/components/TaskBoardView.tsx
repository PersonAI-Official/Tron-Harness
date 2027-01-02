import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Columns3, LayoutGrid } from "lucide-react";
import { useTranslation } from "react-i18next";

import { SelectInput } from "@/components/forms";
import { SearchField } from "@/components/search-field";
import { Button } from "@/components/ui/button";
import { SelectItem } from "@/components/ui/select";
import type { WorkspaceInternalAgentRecord } from "@/domain/agent/model";
import {
  presetScaleFactor,
  quadrantIdForPriority,
  resolveStoredBoardScale,
  resolveStoredViewMode,
  TASK_BOARD_BASE_COLUMN_PADDING,
  TASK_BOARD_BASE_COLUMN_WIDTH,
  TASK_BOARD_BASE_GAP,
  TASK_BOARD_SCALE_PRESETS,
  TASK_BOARD_SCALE_STORAGE_KEY,
  TASK_BOARD_VIEW_MODE_STORAGE_KEY,
  type KanbanColumn,
  type TaskBoardArchivedFilter,
  type TaskBoardScalePreset,
  type TaskBoardViewMode,
  type TaskListItem,
  type TaskPriority,
  type TaskQuadrantId,
  type TaskStatus,
  type TaskType,
} from "@/domain/task/model";
import { cn } from "@/shared/lib/utils";

import { buildTaskDragPreview } from "./TaskBoardCard";
import { TaskKanbanBoard } from "./TaskKanbanBoard";
import { TaskQuadrantBoard } from "./TaskQuadrantBoard";

export interface TaskBoardViewProps {
  columns: KanbanColumn[];
  priorities: TaskPriority[];
  taskTypes: TaskType[];
  internalAgentsByCode: Map<string, WorkspaceInternalAgentRecord>;
  archivedFilter: TaskBoardArchivedFilter;
  onArchivedFilterChange: (value: TaskBoardArchivedFilter) => void;
  searchInput: string;
  onSearchInputChange: (value: string) => void;
  taskType: TaskType | "";
  onTaskTypeChange: (value: TaskType | "") => void;
  priority: string;
  onPriorityChange: (value: string) => void;
  selectedTaskCode: string | null;
  pendingTaskCode: string | null;
  onSelectTask: (task: TaskListItem) => void;
  onCreateTask: (preset?: { priority?: TaskPriority }) => void;
  onRefresh: () => void;
  onMoveTaskStatus: (task: TaskListItem, nextStatus: TaskStatus) => Promise<void>;
  onMoveTaskPriority: (task: TaskListItem, nextPriority: TaskPriority) => Promise<void>;
  onExecuteTask: (task: TaskListItem) => void;
  onArchiveTask: (task: TaskListItem) => void;
  onRestoreTask: (task: TaskListItem) => void;
  onDeleteTask: (task: TaskListItem) => void;
  defaultViewMode?: TaskBoardViewMode;
  storageKeyPrefix?: string;
}

function safeReadStorage(key: string): string | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function safeWriteStorage(key: string, value: string): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or restricted-environment errors.
  }
}

export function TaskBoardView({
  archivedFilter,
  columns,
  defaultViewMode = "kanban",
  internalAgentsByCode,
  onArchiveTask,
  onArchivedFilterChange,
  onCreateTask,
  onDeleteTask,
  onExecuteTask,
  onMoveTaskPriority,
  onMoveTaskStatus,
  onPriorityChange,
  onRefresh,
  onRestoreTask,
  onSearchInputChange,
  onSelectTask,
  onTaskTypeChange,
  pendingTaskCode,
  priorities,
  priority,
  searchInput,
  selectedTaskCode,
  storageKeyPrefix,
  taskType,
  taskTypes,
}: TaskBoardViewProps) {
  const { t } = useTranslation(["pages"]);
  const viewModeStorageKey = storageKeyPrefix ? `${storageKeyPrefix}.viewMode` : TASK_BOARD_VIEW_MODE_STORAGE_KEY;
  const scaleStorageKey = storageKeyPrefix ? `${storageKeyPrefix}.boardScale` : TASK_BOARD_SCALE_STORAGE_KEY;

  const [viewMode, setViewMode] = useState<TaskBoardViewMode>(() => (
    resolveStoredViewMode(safeReadStorage(viewModeStorageKey), defaultViewMode)
  ));
  const [boardScalePreset, setBoardScalePreset] = useState<TaskBoardScalePreset>(() => (
    resolveStoredBoardScale(safeReadStorage(scaleStorageKey))
  ));
  const [statusFilter, setStatusFilter] = useState<TaskStatus | "">("");
  const [hideClosed, setHideClosed] = useState(false);
  const [boardViewportWidth, setBoardViewportWidth] = useState(0);
  const [draggedTask, setDraggedTask] = useState<TaskListItem | null>(null);
  const [dragOverStatus, setDragOverStatus] = useState<TaskStatus | null>(null);
  const [dragOverQuadrantId, setDragOverQuadrantId] = useState<TaskQuadrantId | null>(null);

  const boardViewportRef = useRef<HTMLDivElement | null>(null);
  const dragPreviewRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    safeWriteStorage(viewModeStorageKey, viewMode);
  }, [viewMode, viewModeStorageKey]);

  useEffect(() => {
    safeWriteStorage(scaleStorageKey, boardScalePreset);
  }, [boardScalePreset, scaleStorageKey]);

  useEffect(() => {
    const viewport = boardViewportRef.current;
    if (!viewport) return undefined;

    const updateViewportWidth = () => {
      setBoardViewportWidth(viewport.clientWidth);
    };
    updateViewportWidth();

    const observer = new ResizeObserver((entries) => {
      const nextWidth = entries[0]?.contentRect.width ?? viewport.clientWidth;
      setBoardViewportWidth(nextWidth);
    });
    observer.observe(viewport);
    return () => observer.disconnect();
  }, []);

  const statusTitleByCode = useMemo(
    () => new Map(columns.map((column) => [column.status, column.title])),
    [columns],
  );

  const statusOptions = useMemo(
    () => columns.map((column) => ({ status: column.status, title: column.title })),
    [columns],
  );

  useEffect(() => {
    if (!statusFilter) return;
    if (!statusOptions.some((option) => option.status === statusFilter)) {
      setStatusFilter("");
    }
  }, [statusFilter, statusOptions]);

  const rootTaskColumns = useMemo(() => (
    columns.map((column) => ({
      ...column,
      tasks: column.tasks.filter((task) => {
        if (task.parentTaskCode) return false;
        if (archivedFilter === "archived") return Boolean(task.archivedAt);
        if (archivedFilter === "active") return !task.archivedAt;
        return true;
      }),
    }))
  ), [archivedFilter, columns]);

  const quadrantTasks = useMemo(() => {
    const items = rootTaskColumns.flatMap((column) => column.tasks);
    return items.filter((task) => {
      if (hideClosed && task.status === "CLOSED") return false;
      if (statusFilter && task.status !== statusFilter) return false;
      return true;
    });
  }, [hideClosed, rootTaskColumns, statusFilter]);

  const fitBoardScale = useMemo(() => {
    if (!columns.length || boardViewportWidth <= 0) return 1;
    if (viewMode === "quadrant") return 1;
    const naturalBoardWidth = columns.length * TASK_BOARD_BASE_COLUMN_WIDTH
      + Math.max(0, columns.length - 1) * TASK_BOARD_BASE_GAP;
    return Math.min(1, boardViewportWidth / naturalBoardWidth);
  }, [boardViewportWidth, columns.length, viewMode]);

  const boardScale = presetScaleFactor(boardScalePreset) ?? fitBoardScale;
  const boardScalePercent = Math.round(boardScale * 100);
  const boardLayout = useMemo(() => ({
    dense: boardScale < 0.72,
    columnGap: TASK_BOARD_BASE_GAP * boardScale,
    columnPadding: TASK_BOARD_BASE_COLUMN_PADDING * boardScale,
    columnWidth: TASK_BOARD_BASE_COLUMN_WIDTH * boardScale,
  }), [boardScale]);

  const cleanupDragPreview = useCallback(() => {
    dragPreviewRef.current?.remove();
    dragPreviewRef.current = null;
  }, []);

  const clearDragState = useCallback(() => {
    cleanupDragPreview();
    setDraggedTask(null);
    setDragOverStatus(null);
    setDragOverQuadrantId(null);
  }, [cleanupDragPreview]);

  useEffect(() => cleanupDragPreview, [cleanupDragPreview]);

  const parseDraggedTask = useCallback((event: React.DragEvent<HTMLElement>) => {
    if (draggedTask) return draggedTask;
    const serialized = event.dataTransfer.getData("application/json");
    if (!serialized) return null;
    try {
      return JSON.parse(serialized) as TaskListItem;
    } catch {
      return null;
    }
  }, [draggedTask]);

  const handleCardDragStart = useCallback((task: TaskListItem, event: React.DragEvent<HTMLButtonElement>) => {
    if (pendingTaskCode || task.archivedAt) {
      event.preventDefault();
      return;
    }
    clearDragState();
    setDraggedTask(task);
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", task.taskCode);
    event.dataTransfer.setData("application/json", JSON.stringify(task));
    const dragPreview = buildTaskDragPreview(event.currentTarget);
    if (!dragPreview) return;
    dragPreviewRef.current = dragPreview.preview;
    event.dataTransfer.setDragImage(dragPreview.preview, dragPreview.previewOffsetX, dragPreview.previewOffsetY);
  }, [clearDragState, pendingTaskCode]);

  const handleColumnDragOver = useCallback((status: TaskStatus, event: React.DragEvent<HTMLElement>) => {
    const task = parseDraggedTask(event);
    if (!task || pendingTaskCode) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    if (task.status === status) {
      setDragOverStatus(null);
      return;
    }
    setDragOverStatus(status);
  }, [parseDraggedTask, pendingTaskCode]);

  const handleColumnDrop = useCallback(async (status: TaskStatus, event: React.DragEvent<HTMLElement>) => {
    event.preventDefault();
    const task = parseDraggedTask(event);
    clearDragState();
    if (!task || pendingTaskCode || task.status === status) return;
    await onMoveTaskStatus(task, status);
  }, [clearDragState, onMoveTaskStatus, parseDraggedTask, pendingTaskCode]);

  const handleQuadrantDragOver = useCallback((
    quadrantId: TaskQuadrantId,
    _priority: TaskPriority,
    event: React.DragEvent<HTMLElement>,
  ) => {
    const task = parseDraggedTask(event);
    if (!task || pendingTaskCode) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    if (quadrantIdForPriority(task.priority) === quadrantId) {
      setDragOverQuadrantId(null);
      return;
    }
    setDragOverQuadrantId(quadrantId);
  }, [parseDraggedTask, pendingTaskCode]);

  const handleQuadrantDrop = useCallback(async (
    quadrantId: TaskQuadrantId,
    nextPriority: TaskPriority,
    event: React.DragEvent<HTMLElement>,
  ) => {
    event.preventDefault();
    const task = parseDraggedTask(event);
    clearDragState();
    if (!task || pendingTaskCode || quadrantIdForPriority(task.priority) === quadrantId) return;
    await onMoveTaskPriority(task, nextPriority);
  }, [clearDragState, onMoveTaskPriority, parseDraggedTask, pendingTaskCode]);

  const isQuadrant = viewMode === "quadrant";

  return (
    <div className={cn("@container flex min-w-0 flex-col", isQuadrant ? "min-h-full md:h-full md:min-h-0" : "min-h-full")}>
      <div className="mb-4 flex min-w-0 items-center gap-2.5 overflow-x-auto pb-1">
        <div className="min-w-48 flex-1">
          <SearchField
            ariaLabel={t("pages:tasks.kanban.search", "Search")}
            placeholder={t("pages:tasks.kanban.searchPlaceholder", "Filter task code, title, or description...")}
            value={searchInput}
            onChange={onSearchInputChange}
          />
        </div>

        <div className="w-32 shrink-0">
          <SelectInput
            aria-label={t("pages:tasks.kanban.taskTypeFilter", "Task type filter")}
            value={taskType}
            onValueChange={(value) => onTaskTypeChange(value as TaskType | "")}
          >
            <SelectItem value="">{t("pages:tasks.kanban.allTypes", "All")}</SelectItem>
            {taskTypes.map((item) => (
              <SelectItem key={item} value={item}>
                {t(`pages:tasks.types.${item}`, item)}
              </SelectItem>
            ))}
          </SelectInput>
        </div>

        {isQuadrant ? (
          <div className="w-36 shrink-0">
            <SelectInput
              aria-label={t("pages:tasks.kanban.statusFilter", "Task status filter")}
              value={statusFilter}
              onValueChange={(value) => {
                const nextStatus = (value ?? "") as TaskStatus | "";
                setStatusFilter(nextStatus);
                if (nextStatus === "CLOSED") {
                  setHideClosed(false);
                }
              }}
            >
              <SelectItem value="">{t("pages:tasks.kanban.allStatuses", "All statuses")}</SelectItem>
              {statusOptions.map((item) => (
                <SelectItem key={item.status} value={item.status}>
                  {item.title}
                </SelectItem>
              ))}
            </SelectInput>
          </div>
        ) : (
          <div className="w-36 shrink-0">
            <SelectInput
              aria-label={t("pages:tasks.kanban.priorityFilter", "Task priority filter")}
              value={priority}
              onValueChange={(value) => onPriorityChange(value ?? "")}
            >
              <SelectItem value="">{t("pages:tasks.kanban.allPriorities", "All priorities")}</SelectItem>
              {priorities.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(`pages:tasks.priorities.${item}`, item)}
                </SelectItem>
              ))}
            </SelectInput>
          </div>
        )}

        <div className="w-32 shrink-0">
          <SelectInput
            aria-label={t("pages:tasks.kanban.archivedFilter", "Task archive filter")}
            value={archivedFilter}
            onValueChange={(value) => onArchivedFilterChange(value as TaskBoardArchivedFilter)}
          >
            <SelectItem value="all">{t("pages:tasks.kanban.archivedFilterAll", "All")}</SelectItem>
            <SelectItem value="archived">{t("pages:tasks.kanban.archivedFilterArchived", "Archived")}</SelectItem>
            <SelectItem value="active">{t("pages:tasks.kanban.archivedFilterActive", "Not archived")}</SelectItem>
          </SelectInput>
        </div>

        {isQuadrant ? (
          <button
            aria-pressed={hideClosed}
            className={cn(
              "inline-flex h-10 shrink-0 items-center gap-1.5 rounded-lg border px-3 text-xs whitespace-nowrap transition-colors",
              hideClosed
                ? "border-[var(--color-primary)] bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)]"
                : "border-[var(--color-outline-variant)] bg-[var(--color-surface-container)] text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
            )}
            data-testid="task-quadrant-hide-closed"
            type="button"
            onClick={() => {
              setHideClosed((prev) => {
                const next = !prev;
                if (next && statusFilter === "CLOSED") {
                  setStatusFilter("");
                }
                return next;
              });
            }}
          >
            <span
              aria-hidden="true"
              className={cn(
                "size-2 rounded-full border",
                hideClosed
                  ? "border-[var(--color-primary)] bg-[var(--color-primary)]"
                  : "border-[var(--color-on-surface-variant)]",
              )}
            />
            {t("pages:tasks.kanban.hideClosed", "Hide closed")}
          </button>
        ) : null}

        <div
          aria-label={t("pages:tasks.kanban.viewModeLabel", "Switch task view")}
          className="ml-auto inline-flex h-10 shrink-0 items-center rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container)] p-0.5"
          role="tablist"
        >
          <button
            aria-selected={!isQuadrant}
            className={cn(
              "inline-flex h-8.5 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium whitespace-nowrap transition-colors",
              !isQuadrant
                ? "bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)] shadow-sm"
                : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
            )}
            data-testid="task-view-kanban"
            role="tab"
            type="button"
            onClick={() => {
              clearDragState();
              setStatusFilter("");
              setViewMode("kanban");
            }}
          >
            <Columns3 className="size-3.5" />
            {t("pages:tasks.kanban.viewKanban", "Kanban")}
          </button>
          <button
            aria-selected={isQuadrant}
            className={cn(
              "inline-flex h-8.5 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium whitespace-nowrap transition-colors",
              isQuadrant
                ? "bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)] shadow-sm"
                : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
            )}
            data-testid="task-view-quadrant"
            role="tab"
            type="button"
            onClick={() => {
              clearDragState();
              if (priority) onPriorityChange("");
              setViewMode("quadrant");
            }}
          >
            <LayoutGrid className="size-3.5" />
            {t("pages:tasks.kanban.viewQuadrant", "Quadrant")}
          </button>
        </div>

        <SelectInput
          aria-label={t("pages:tasks.kanban.scale", "Task board scale")}
          className="w-36 shrink-0 bg-[var(--color-elevated-surface)]"
          value={boardScalePreset}
          onValueChange={(value) => setBoardScalePreset(value as TaskBoardScalePreset)}
        >
          <SelectItem value="fit">
            {t("pages:tasks.taskFlows.fit", "Fit ({{percent}}%)", { percent: boardScalePercent })}
          </SelectItem>
          {TASK_BOARD_SCALE_PRESETS.map((preset) => (
            <SelectItem key={preset.value} value={preset.value}>
              {preset.label}
            </SelectItem>
          ))}
        </SelectInput>

        <Button className="shrink-0" size="lg" variant="outline" onClick={onRefresh}>
          {t("pages:tasks.taskFlows.actions.refresh", "Refresh")}
        </Button>
        <Button className="shrink-0" size="lg" onClick={() => onCreateTask()}>
          {t("pages:tasks.actions.new", "New")}
        </Button>
      </div>

      <div
        className={cn(
          "flex min-h-64 min-w-0 flex-1 pb-4",
          isQuadrant ? "md:min-h-0 md:overflow-hidden md:pb-0" : "overflow-x-auto overscroll-x-contain",
        )}
        ref={boardViewportRef}
      >
        {isQuadrant ? (
          <TaskQuadrantBoard
            dragOverQuadrantId={dragOverQuadrantId}
            draggedTask={draggedTask}
            internalAgentsByCode={internalAgentsByCode}
            pendingTaskCode={pendingTaskCode}
            scale={boardScale}
            selectedTaskCode={selectedTaskCode}
            statusTitleByCode={statusTitleByCode}
            tasks={quadrantTasks}
            onArchiveTask={onArchiveTask}
            onCardDragEnd={clearDragState}
            onCardDragStart={handleCardDragStart}
            onDeleteTask={onDeleteTask}
            onExecuteTask={onExecuteTask}
            onQuadrantDragLeave={() => setDragOverQuadrantId(null)}
            onQuadrantDragOver={handleQuadrantDragOver}
            onQuadrantDrop={handleQuadrantDrop}
            onQuickCreate={(presetPriority) => onCreateTask({ priority: presetPriority })}
            onRestoreTask={onRestoreTask}
            onSelectTask={onSelectTask}
          />
        ) : (
          <TaskKanbanBoard
            columnGap={boardLayout.columnGap}
            columnPadding={boardLayout.columnPadding}
            columnWidth={boardLayout.columnWidth}
            columns={rootTaskColumns}
            dense={boardLayout.dense}
            dragOverStatus={dragOverStatus}
            draggedTask={draggedTask}
            internalAgentsByCode={internalAgentsByCode}
            pendingTaskCode={pendingTaskCode}
            selectedTaskCode={selectedTaskCode}
            onArchiveTask={onArchiveTask}
            onCardDragEnd={clearDragState}
            onCardDragStart={handleCardDragStart}
            onColumnDragLeave={() => setDragOverStatus(null)}
            onColumnDragOver={handleColumnDragOver}
            onColumnDrop={handleColumnDrop}
            onDeleteTask={onDeleteTask}
            onExecuteTask={onExecuteTask}
            onRestoreTask={onRestoreTask}
            onSelectTask={onSelectTask}
          />
        )}
      </div>
    </div>
  );
}
