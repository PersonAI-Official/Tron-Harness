import { Archive } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Badge } from "@/components/ui/badge";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { AgentAvatar } from "@/domain/agent/components/AgentAvatarPicker";
import {
  taskPriorityTone,
  taskStatusTone,
  taskTypeMarkerClass,
  type TaskListItem,
} from "@/domain/task/model";
import { cn } from "@/shared/lib/utils";

export function buildTaskDragPreview(card: HTMLButtonElement) {
  const bounds = card.getBoundingClientRect();
  const previewCard = card.cloneNode(true);
  if (!(previewCard instanceof HTMLButtonElement)) return null;

  const preview = document.createElement("div");
  const previewPadding = 18;
  preview.setAttribute("aria-hidden", "true");
  Object.assign(preview.style, {
    background: "transparent",
    left: "-1000px",
    padding: `${previewPadding}px`,
    pointerEvents: "none",
    position: "fixed",
    top: "-1000px",
    width: `${bounds.width + previewPadding * 2}px`,
    zIndex: "9999",
  });

  previewCard.setAttribute("aria-hidden", "true");
  previewCard.tabIndex = -1;
  Object.assign(previewCard.style, {
    background: "var(--color-elevated-surface-strong)",
    borderColor: "var(--color-primary)",
    boxShadow: "0 18px 40px rgba(15, 23, 42, 0.18)",
    margin: "0",
    opacity: "1",
    transform: "translateY(-1px)",
    width: `${bounds.width}px`,
  });

  preview.appendChild(previewCard);
  document.body.appendChild(preview);
  return {
    bounds,
    preview,
    previewOffsetX: previewPadding + Math.min(bounds.width / 2, 96),
    previewOffsetY: previewPadding + 20,
  };
}

export interface TaskBoardCardProps {
  task: TaskListItem;
  badgeMode: "priority" | "status";
  statusLabel?: string;
  agentAvatarId?: string;
  agentName: string;
  archived: boolean;
  selected: boolean;
  dense: boolean;
  dragging: boolean;
  pending: boolean;
  onArchive: () => void;
  onDelete: () => void;
  onDragEnd: () => void;
  onDragStart: (event: React.DragEvent<HTMLButtonElement>) => void;
  onExecute: () => void;
  onRestore: () => void;
  onSelect: () => void;
}

export function TaskBoardCard({
  agentAvatarId,
  agentName,
  archived,
  badgeMode,
  dense,
  dragging,
  onArchive,
  onDelete,
  onDragEnd,
  onDragStart,
  onExecute,
  onRestore,
  onSelect,
  pending,
  selected,
  statusLabel,
  task,
}: TaskBoardCardProps) {
  const { t } = useTranslation(["pages"]);
  const priorityLabel = t(`pages:tasks.priorities.${task.priority}`, task.priority);
  const taskTypeLabel = t(`pages:tasks.types.${task.taskType}`, task.taskType);
  const badgeText = badgeMode === "status" ? (statusLabel || task.status) : priorityLabel;
  const badgeVariant = badgeMode === "status" ? taskStatusTone(task.status) : taskPriorityTone(task.priority);

  return (
    <ContextMenu>
      <ContextMenuTrigger className="block w-full text-left">
        <button
          aria-busy={pending}
          className={cn(
            "relative z-0 flex w-full flex-col rounded-xl border bg-[var(--color-elevated-surface)] text-left shadow-[0_2px_6px_rgba(15,23,42,0.05)] transition-[box-shadow,border-color,background-color,opacity] duration-150 hover:z-10 hover:border-[var(--color-outline)] hover:shadow-[0_3px_10px_rgba(15,23,42,0.06)]",
            dense ? "gap-1 px-2 py-1.5" : "gap-1.5 px-2.5 py-2",
            selected
              ? "border-[var(--color-primary)] shadow-[0_2px_6px_rgba(15,23,42,0.05)]"
              : "border-[var(--color-outline-variant)]",
            dragging
              ? "translate-y-0 border-dashed border-[var(--color-primary)]/35 bg-[var(--color-primary)]/5 opacity-45 shadow-none hover:translate-y-0 hover:shadow-none"
              : "",
            pending ? "cursor-wait opacity-70" : "cursor-grab active:cursor-grabbing",
            archived
              ? "cursor-pointer overflow-hidden border-dashed border-[var(--color-outline)] bg-[var(--color-surface-container)] shadow-none hover:border-[var(--color-outline)] hover:shadow-none"
              : "",
          )}
          data-archived={archived || undefined}
          data-testid={`task-kanban-card-${task.taskCode}`}
          data-theme-anchor="card"
          draggable={!pending && !archived}
          type="button"
          onClick={onSelect}
          onDragEnd={onDragEnd}
          onDragStart={onDragStart}
        >
          {archived ? (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center rounded-[inherit] bg-[var(--color-surface-container)]/35"
              style={{
                backgroundImage:
                  "repeating-linear-gradient(135deg, var(--color-outline-variant) 0 1px, transparent 1px 10px)",
              }}
            >
              <Archive className="size-5 text-[var(--color-on-surface-variant)] opacity-25" />
            </span>
          ) : null}

          <div className="flex min-w-0 items-center justify-between gap-2">
            <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-on-surface-variant)]">
              {task.taskCode}
            </span>
            <div className="flex shrink-0 items-center gap-1">
              {archived ? (
                <span className="sr-only">{t("pages:tasks.kanban.archivedBadge", "Archived")}</span>
              ) : null}
              <Badge
                className="max-w-[5.5rem] shrink-0 truncate whitespace-nowrap px-1.5 text-[11px]"
                size="sm"
                title={badgeText}
                variant={badgeVariant}
              >
                {badgeText}
              </Badge>
            </div>
          </div>

          <div className="flex min-w-0 items-center gap-2">
            <span
              aria-label={taskTypeLabel}
              className={cn("h-3.5 w-1 shrink-0 rounded-full", taskTypeMarkerClass(task.taskType))}
              title={taskTypeLabel}
            />
            <h3
              className="min-w-0 flex-1 truncate text-[12px] font-medium leading-4 text-[var(--color-on-surface)]"
              title={task.title}
            >
              {task.title}
            </h3>
          </div>

          <div className="flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2 text-[11px] text-[var(--color-on-surface-variant)]">
              <span className="truncate whitespace-nowrap">
                {t("pages:tasks.kanban.subtasks", "{{count}} subtasks", { count: task.subtaskCount })}
              </span>
              <span className="shrink-0 font-mono tabular-nums">
                {Math.min(100, Math.max(0, task.progress))}%
              </span>
            </div>
            <AgentAvatar
              alt={agentName}
              avatarId={agentAvatarId}
              className="size-5 shrink-0 rounded-full border border-[var(--color-outline-variant)]"
            />
          </div>
        </button>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem disabled={pending || archived} onClick={onExecute}>
          {t("pages:tasks.detail.actions.execute", "Execute")}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem disabled={pending || archived} onClick={onArchive}>
          {t("pages:tasks.detail.actions.archive", "Archive")}
        </ContextMenuItem>
        <ContextMenuItem disabled={pending || !archived} onClick={onRestore}>
          {t("pages:tasks.detail.actions.restore", "Restore")}
        </ContextMenuItem>
        <ContextMenuItem
          className="text-[var(--color-error)]"
          disabled={pending}
          onClick={onDelete}
        >
          {t("pages:tasks.detail.actions.delete", "Delete")}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}
