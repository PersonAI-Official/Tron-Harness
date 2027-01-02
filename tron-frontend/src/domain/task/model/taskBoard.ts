import {
  compareTaskListItems,
  type KanbanColumn,
  type TaskListItem,
  type TaskPriority,
  type TaskStatus,
  type TaskType,
} from "./TaskModel";

export type TaskBoardViewMode = "kanban" | "quadrant";
export type TaskBoardScalePreset = "fit" | "100" | "90" | "80" | "70" | "60" | "50";
export type TaskBoardArchivedFilter = "all" | "archived" | "active";
export type TaskQuadrantId = "Q1" | "Q2" | "Q3" | "Q4";

export interface TaskQuadrantDefinition {
  id: TaskQuadrantId;
  priority: TaskPriority;
  accentColorVar: string;
}

export interface TaskQuadrantBucket extends TaskQuadrantDefinition {
  tasks: TaskListItem[];
}

export const TASK_BOARD_VIEW_MODE_STORAGE_KEY = "tron.tasks.viewMode";
export const TASK_BOARD_SCALE_STORAGE_KEY = "tron.tasks.boardScale";
export const TASK_BOARD_BASE_COLUMN_WIDTH = 320;
export const TASK_BOARD_BASE_GAP = 16;
export const TASK_BOARD_BASE_COLUMN_PADDING = 12;

export const TASK_BOARD_SCALE_PRESETS: Array<{ label: string; value: Exclude<TaskBoardScalePreset, "fit"> }> = [
  { label: "100%", value: "100" },
  { label: "90%", value: "90" },
  { label: "80%", value: "80" },
  { label: "70%", value: "70" },
  { label: "60%", value: "60" },
  { label: "50%", value: "50" },
];

export const TASK_QUADRANTS: readonly TaskQuadrantDefinition[] = [
  { id: "Q1", priority: "Extra High", accentColorVar: "var(--color-error)" },
  { id: "Q2", priority: "High", accentColorVar: "var(--color-warning)" },
  { id: "Q3", priority: "Medium", accentColorVar: "var(--color-primary)" },
  { id: "Q4", priority: "Low", accentColorVar: "var(--color-on-surface-variant)" },
] as const;

export function resolveStoredViewMode(
  value: string | null,
  fallback: TaskBoardViewMode = "kanban",
): TaskBoardViewMode {
  if (value === "kanban" || value === "quadrant") return value;
  return fallback;
}

export function resolveStoredBoardScale(value: string | null): TaskBoardScalePreset {
  if (
    value === "100"
    || value === "90"
    || value === "80"
    || value === "70"
    || value === "60"
    || value === "50"
  ) {
    return value;
  }
  return "fit";
}

export function presetScaleFactor(preset: TaskBoardScalePreset): number | null {
  if (preset === "fit") return null;
  return Number(preset) / 100;
}

export function quadrantIdForPriority(priority: TaskPriority): TaskQuadrantId {
  if (priority === "Extra High") return "Q1";
  if (priority === "High") return "Q2";
  if (priority === "Medium") return "Q3";
  return "Q4";
}

export function buildTaskQuadrants(tasks: TaskListItem[]): TaskQuadrantBucket[] {
  const buckets: Record<TaskQuadrantId, TaskListItem[]> = {
    Q1: [],
    Q2: [],
    Q3: [],
    Q4: [],
  };

  for (const task of tasks) {
    buckets[quadrantIdForPriority(task.priority)].push(task);
  }

  return TASK_QUADRANTS.map((quadrant) => ({
    ...quadrant,
    tasks: [...buckets[quadrant.id]].sort(compareTaskListItems),
  }));
}

export function moveTaskInColumnsByStatus(
  columns: KanbanColumn[],
  task: TaskListItem,
  nextStatus: TaskStatus,
): KanbanColumn[] {
  return columns.map((column) => {
    if (column.status === task.status && column.status === nextStatus) {
      return column;
    }

    if (column.status === task.status) {
      return {
        ...column,
        tasks: column.tasks.filter((item) => item.taskCode !== task.taskCode),
      };
    }

    if (column.status === nextStatus) {
      const movedTask: TaskListItem = {
        ...task,
        status: nextStatus,
        progress: nextStatus === "CLOSED" ? 100 : task.progress,
      };
      return {
        ...column,
        tasks: [...column.tasks.filter((item) => item.taskCode !== task.taskCode), movedTask].sort(compareTaskListItems),
      };
    }

    return column;
  });
}

export function moveTaskInColumnsByPriority(
  columns: KanbanColumn[],
  task: TaskListItem,
  nextPriority: TaskPriority,
): KanbanColumn[] {
  return columns.map((column) => {
    if (!column.tasks.some((item) => item.taskCode === task.taskCode)) {
      return column;
    }
    return {
      ...column,
      tasks: column.tasks
        .map((item) => (item.taskCode === task.taskCode ? { ...item, priority: nextPriority } : item))
        .sort(compareTaskListItems),
    };
  });
}

export function taskTypeMarkerClass(taskType: TaskType): string {
  if (taskType === "Bug") return "bg-[var(--color-error)]";
  return "bg-[var(--color-primary)]";
}

export function taskPriorityTone(priority: TaskPriority): "error" | "warning" | "outline" {
  if (priority === "Extra High" || priority === "High") return "error";
  if (priority === "Medium") return "warning";
  return "outline";
}

export function taskStatusTone(status: TaskStatus): "success" | "info" | "warning" | "outline" {
  if (status === "CLOSED") return "success";
  if (status === "IN_PROGRESS") return "info";
  if (status === "REOPEN") return "warning";
  return "outline";
}
