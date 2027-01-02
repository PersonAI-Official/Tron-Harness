import { CircleHelp, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";

import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { WorkspaceInternalAgentRecord } from "@/domain/agent/model";
import {
  buildTaskQuadrants,
  quadrantIdForPriority,
  type TaskListItem,
  type TaskPriority,
  type TaskQuadrantId,
  type TaskStatus,
} from "@/domain/task/model";
import { cn } from "@/shared/lib/utils";

import { TaskBoardCard } from "./TaskBoardCard";

export interface TaskQuadrantBoardProps {
  tasks: TaskListItem[];
  scale: number;
  statusTitleByCode: Map<TaskStatus, string>;
  internalAgentsByCode: Map<string, WorkspaceInternalAgentRecord>;
  selectedTaskCode: string | null;
  pendingTaskCode: string | null;
  draggedTask: TaskListItem | null;
  dragOverQuadrantId: TaskQuadrantId | null;
  onQuadrantDragLeave: () => void;
  onQuadrantDragOver: (quadrantId: TaskQuadrantId, priority: TaskPriority, event: React.DragEvent<HTMLElement>) => void;
  onQuadrantDrop: (quadrantId: TaskQuadrantId, priority: TaskPriority, event: React.DragEvent<HTMLElement>) => void;
  onCardDragStart: (task: TaskListItem, event: React.DragEvent<HTMLButtonElement>) => void;
  onCardDragEnd: () => void;
  onQuickCreate: (priority: TaskPriority) => void;
  onSelectTask: (task: TaskListItem) => void;
  onExecuteTask: (task: TaskListItem) => void;
  onArchiveTask: (task: TaskListItem) => void;
  onRestoreTask: (task: TaskListItem) => void;
  onDeleteTask: (task: TaskListItem) => void;
}

export function TaskQuadrantBoard({
  dragOverQuadrantId,
  draggedTask,
  internalAgentsByCode,
  onArchiveTask,
  onCardDragEnd,
  onCardDragStart,
  onDeleteTask,
  onExecuteTask,
  onQuadrantDragLeave,
  onQuadrantDragOver,
  onQuadrantDrop,
  onQuickCreate,
  onRestoreTask,
  onSelectTask,
  pendingTaskCode,
  scale,
  selectedTaskCode,
  statusTitleByCode,
  tasks,
}: TaskQuadrantBoardProps) {
  const { t } = useTranslation(["pages"]);
  const quadrants = buildTaskQuadrants(tasks);
  const dense = scale <= 0.8;
  const minCardWidth = Math.max(135, Math.round(260 * scale));
  const innerGridStyle: React.CSSProperties = {
    gridTemplateColumns: `repeat(auto-fill, minmax(min(100%, ${minCardWidth}px), 1fr))`,
  };

  return (
    <TooltipProvider>
      <div className="flex min-h-0 flex-1 flex-col gap-2">
        <div className="hidden grid-cols-[20px_1fr_1fr] items-center gap-2.5 text-[11px] font-medium text-[var(--color-on-surface-variant)] md:grid">
          <span />
          <div className="flex items-center justify-center gap-2">
            <span className="h-px flex-1 bg-[var(--color-outline-variant)]" />
            <span>{t("pages:tasks.kanban.axis.urgent", "Urgent")}</span>
            <span className="h-px flex-1 bg-[var(--color-outline-variant)]" />
          </div>
          <div className="flex items-center justify-center gap-2">
            <span className="h-px flex-1 bg-[var(--color-outline-variant)]" />
            <span>{t("pages:tasks.kanban.axis.notUrgent", "Not Urgent")}</span>
            <span className="h-px flex-1 bg-[var(--color-outline-variant)]" />
          </div>
        </div>

        <div className="grid min-h-0 flex-1 grid-cols-1 items-stretch gap-2 md:grid-cols-[20px_1fr]">
          <div className="hidden flex-col justify-between gap-2.5 py-2 text-[11px] font-medium text-[var(--color-on-surface-variant)] md:flex">
            <div className="flex flex-1 flex-col items-center justify-center gap-2">
              <span className="w-px flex-1 bg-[var(--color-outline-variant)]" />
              <span className="tracking-[0.28em] [writing-mode:vertical-rl]">
                {t("pages:tasks.kanban.axis.important", "Important")}
              </span>
              <span className="w-px flex-1 bg-[var(--color-outline-variant)]" />
            </div>
            <div className="flex flex-1 flex-col items-center justify-center gap-2">
              <span className="w-px flex-1 bg-[var(--color-outline-variant)]" />
              <span className="tracking-[0.28em] [writing-mode:vertical-rl]">
                {t("pages:tasks.kanban.axis.notImportant", "Not Important")}
              </span>
              <span className="w-px flex-1 bg-[var(--color-outline-variant)]" />
            </div>
          </div>

          <div className={cn("grid min-h-0 flex-1 grid-cols-1 md:grid-cols-2 md:grid-rows-2", dense ? "gap-2" : "gap-2.5")}>
            {quadrants.map((quadrant) => {
              const title = t(`pages:tasks.kanban.quadrants.${quadrant.id}.title`, quadrant.id);
              const hint = t(`pages:tasks.kanban.quadrants.${quadrant.id}.hint`, "");
              const quickAddLabel = t(`pages:tasks.kanban.quadrants.${quadrant.id}.quickAdd`, "New task");
              const releaseText = t(`pages:tasks.kanban.quadrants.${quadrant.id}.releaseToMove`, "Release to move");
              const isDragOver = dragOverQuadrantId === quadrant.id
                && draggedTask !== null
                && quadrantIdForPriority(draggedTask.priority) !== quadrant.id;

              return (
                <section
                  aria-label={title}
                  className={cn(
                    "flex min-h-[220px] min-w-0 flex-col overflow-hidden rounded-2xl border bg-[var(--color-surface-container)] transition-[background-color,box-shadow,border-color] duration-150 md:min-h-0",
                    dense ? "gap-1.5 p-2" : "gap-2 p-2.5",
                  )}
                  data-task-quadrant={quadrant.id}
                  data-testid={`task-quadrant-dropzone-${quadrant.id}`}
                  data-theme-anchor="panel"
                  key={quadrant.id}
                  style={{
                    backgroundColor: isDragOver
                      ? `color-mix(in srgb, ${quadrant.accentColorVar} 8%, var(--color-surface-container))`
                      : undefined,
                    borderColor: isDragOver
                      ? `color-mix(in srgb, ${quadrant.accentColorVar} 55%, var(--color-outline-variant))`
                      : "var(--color-outline-variant)",
                    boxShadow: isDragOver
                      ? `inset 0 0 0 1px color-mix(in srgb, ${quadrant.accentColorVar} 25%, transparent)`
                      : undefined,
                  }}
                  onDragLeave={(event) => {
                    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                      onQuadrantDragLeave();
                    }
                  }}
                  onDragOver={(event) => onQuadrantDragOver(quadrant.id, quadrant.priority, event)}
                  onDrop={(event) => onQuadrantDrop(quadrant.id, quadrant.priority, event)}
                >
                  <div
                    className="flex items-center justify-between gap-2 border-b-2 px-1 pb-2"
                    style={{
                      borderBottomColor: `color-mix(in srgb, ${quadrant.accentColorVar} 42%, var(--color-outline-variant))`,
                    }}
                  >
                    <div className="flex min-w-0 items-center gap-1.5">
                      <span
                        aria-hidden="true"
                        className="size-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: quadrant.accentColorVar }}
                      />
                      <h2 className="truncate text-[12px] font-semibold text-[var(--color-on-surface)]">
                        {title}
                      </h2>
                      <Tooltip>
                        <TooltipTrigger
                          aria-label={hint}
                          delay={150}
                          render={
                            <button
                              className="inline-flex size-4 shrink-0 cursor-help items-center justify-center rounded-full text-[var(--color-on-surface-variant)] transition-colors hover:text-[var(--color-on-surface)]"
                              type="button"
                            />
                          }
                        >
                          <CircleHelp className="size-3.5" />
                        </TooltipTrigger>
                        <TooltipContent
                          align="start"
                          className="max-w-none whitespace-nowrap px-2.5 py-1.5"
                          side="bottom"
                        >
                          {hint}
                        </TooltipContent>
                      </Tooltip>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      <button
                        aria-label={quickAddLabel}
                        className="inline-flex size-6 items-center justify-center rounded-md border border-transparent text-[var(--color-on-surface-variant)] transition-colors hover:border-[var(--color-outline-variant)] hover:bg-[var(--color-elevated-surface)] hover:text-[var(--color-on-surface)]"
                        data-testid={`task-quadrant-add-${quadrant.id}`}
                        title={quickAddLabel}
                        type="button"
                        onClick={() => onQuickCreate(quadrant.priority)}
                      >
                        <Plus className="size-3.5" />
                      </button>
                      <span
                        className={cn(
                          "rounded-full border px-2 py-0.5 font-mono text-[11px] tabular-nums transition-colors",
                          isDragOver
                            ? "border-transparent text-[var(--color-background)]"
                            : "border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] text-[var(--color-on-surface-variant)]",
                        )}
                        style={isDragOver ? { backgroundColor: quadrant.accentColorVar } : undefined}
                      >
                        {quadrant.tasks.length}
                      </span>
                    </div>
                  </div>

                  <div
                    className="min-h-0 flex-1 overflow-y-auto pr-0.5"
                    onDragOver={(event) => onQuadrantDragOver(quadrant.id, quadrant.priority, event)}
                    onDrop={(event) => onQuadrantDrop(quadrant.id, quadrant.priority, event)}
                  >
                    {isDragOver ? (
                      <div
                        className="mb-2 rounded-xl border border-dashed px-2.5 py-1.5 text-[11px] font-medium"
                        style={{
                          backgroundColor: `color-mix(in srgb, ${quadrant.accentColorVar} 10%, var(--color-elevated-surface))`,
                          borderColor: `color-mix(in srgb, ${quadrant.accentColorVar} 45%, transparent)`,
                          color: quadrant.accentColorVar,
                        }}
                      >
                        {releaseText}
                      </div>
                    ) : null}

                    {quadrant.tasks.length ? (
                      <div className={cn("grid", dense ? "gap-1.5" : "gap-2")} style={innerGridStyle}>
                        {quadrant.tasks.map((task) => {
                          const agent = internalAgentsByCode.get(task.agentCode);
                          return (
                            <TaskBoardCard
                              agentAvatarId={agent?.avatarId}
                              agentName={agent?.name || task.agentCode}
                              archived={Boolean(task.archivedAt)}
                              badgeMode="status"
                              dense={dense}
                              dragging={draggedTask?.taskCode === task.taskCode}
                              key={task.taskCode}
                              pending={pendingTaskCode === task.taskCode}
                              selected={selectedTaskCode === task.taskCode}
                              statusLabel={statusTitleByCode.get(task.status) ?? task.status}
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
                        })}
                      </div>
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
        </div>
      </div>
    </TooltipProvider>
  );
}
