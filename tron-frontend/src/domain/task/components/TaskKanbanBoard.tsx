import { useTranslation } from "react-i18next";

import type { WorkspaceInternalAgentRecord } from "@/domain/agent/model";
import type { KanbanColumn, TaskListItem, TaskStatus } from "@/domain/task/model";
import { cn } from "@/shared/lib/utils";

import { TaskBoardCard } from "./TaskBoardCard";

export interface TaskKanbanBoardProps {
  columns: KanbanColumn[];
  columnGap: number;
  columnPadding: number;
  columnWidth: number;
  dense: boolean;
  internalAgentsByCode: Map<string, WorkspaceInternalAgentRecord>;
  selectedTaskCode: string | null;
  pendingTaskCode: string | null;
  draggedTask: TaskListItem | null;
  dragOverStatus: TaskStatus | null;
  onColumnDragLeave: () => void;
  onColumnDragOver: (status: TaskStatus, event: React.DragEvent<HTMLElement>) => void;
  onColumnDrop: (status: TaskStatus, event: React.DragEvent<HTMLElement>) => void;
  onCardDragStart: (task: TaskListItem, event: React.DragEvent<HTMLButtonElement>) => void;
  onCardDragEnd: () => void;
  onSelectTask: (task: TaskListItem) => void;
  onExecuteTask: (task: TaskListItem) => void;
  onArchiveTask: (task: TaskListItem) => void;
  onRestoreTask: (task: TaskListItem) => void;
  onDeleteTask: (task: TaskListItem) => void;
}

export function TaskKanbanBoard({
  columnGap,
  columnPadding,
  columnWidth,
  columns,
  dense,
  dragOverStatus,
  draggedTask,
  internalAgentsByCode,
  onArchiveTask,
  onCardDragEnd,
  onCardDragStart,
  onColumnDragLeave,
  onColumnDragOver,
  onColumnDrop,
  onDeleteTask,
  onExecuteTask,
  onRestoreTask,
  onSelectTask,
  pendingTaskCode,
  selectedTaskCode,
}: TaskKanbanBoardProps) {
  const { t } = useTranslation(["pages"]);

  return (
    <div className="flex min-h-0 flex-1" style={{ gap: `${columnGap}px` }}>
      {columns.map((column) => {
        const isDragOver = dragOverStatus === column.status && draggedTask?.status !== column.status;
        return (
          <section
            aria-label={t("pages:tasks.taskFlows.aria.taskColumn", "{{name}} task column", { name: column.title })}
            className={cn(
              "flex min-w-0 shrink-0 grow flex-col overflow-hidden rounded-2xl bg-[var(--color-surface-container)] transition-[background-color,box-shadow,border-color] duration-150",
              isDragOver
                ? "bg-[var(--color-primary)]/6 ring-1 ring-inset ring-[var(--color-primary)]/25"
                : "",
            )}
            data-task-kanban-column={column.status}
            data-testid={`task-kanban-dropzone-${column.status}`}
            data-theme-anchor="panel"
            key={column.status}
            style={{
              gap: `${Math.max(8, columnGap * 0.75)}px`,
              padding: `${columnPadding}px`,
              width: `${columnWidth}px`,
            }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                onColumnDragLeave();
              }
            }}
            onDragOver={(event) => onColumnDragOver(column.status, event)}
            onDrop={(event) => onColumnDrop(column.status, event)}
          >
            <div className="flex items-center justify-between border-b-2 border-[var(--color-outline-variant)] px-1 py-1">
              <h2
                className="min-w-0 truncate text-[11px] font-semibold uppercase text-[var(--color-on-surface-variant)]"
                title={column.title}
              >
                {column.title}
              </h2>
              <span
                className={cn(
                  "rounded-full px-2 py-0.5 font-mono text-[11px] tabular-nums transition-colors",
                  isDragOver
                    ? "bg-[var(--color-primary)] text-[var(--color-on-primary)]"
                    : "bg-[var(--color-surface-container-high)] text-[var(--color-on-surface-variant)]",
                )}
              >
                {column.tasks.length}
              </span>
            </div>

            <div
              className={cn("min-h-0 flex-1 overflow-y-auto", dense ? "space-y-1.5" : "space-y-2")}
              onDragOver={(event) => onColumnDragOver(column.status, event)}
              onDrop={(event) => onColumnDrop(column.status, event)}
            >
              {isDragOver ? (
                <div className="rounded-xl border border-dashed border-[var(--color-primary)]/40 bg-[var(--color-elevated-surface-strong)] px-2.5 py-1.5 text-[11px] font-medium text-[var(--color-primary)]">
                  {t("pages:tasks.taskFlows.drag.releaseToMove", "Release to move into {{status}}", { status: column.title })}
                </div>
              ) : null}

              {column.tasks.length ? (
                column.tasks.map((task) => {
                  const agent = internalAgentsByCode.get(task.agentCode);
                  return (
                    <TaskBoardCard
                      agentAvatarId={agent?.avatarId}
                      agentName={agent?.name || task.agentCode}
                      archived={Boolean(task.archivedAt)}
                      badgeMode="priority"
                      dense={dense}
                      dragging={draggedTask?.taskCode === task.taskCode}
                      key={task.taskCode}
                      pending={pendingTaskCode === task.taskCode}
                      selected={selectedTaskCode === task.taskCode}
                      task={task}
                      onArchive={() => onArchiveTask(task)}
                      onDelete={() => onDeleteTask(task)}
                      onDragEnd={onCardDragEnd}
                      onDragStart={(event) => onCardDragStart(task, event)}
                      onExecute={() => onExecuteTask(task)}
                      onRestore={() => onRestoreTask(task)}
                      onSelect={() => onSelectTask(task)}
                    />
                  );
                })
              ) : (
                <div className="rounded-xl border border-dashed border-[var(--color-outline-variant)] py-6 text-center text-[11px] text-[var(--color-on-surface-variant)]">
                  {t("pages:tasks.kanban.emptyCell", "Empty")}
                </div>
              )}
            </div>
          </section>
        );
      })}
    </div>
  );
}
