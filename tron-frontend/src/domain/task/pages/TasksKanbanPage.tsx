import {
  useCallback,
  useEffect,
  useMemo,
  useState,
} from "react";
import { useNavigate } from "react-router";
import { useTranslation } from "react-i18next";

import { ConfirmDialog } from "@/components/confirm-dialog";
import { useToast } from "@/components/ui/toast";
import { fetchWorkspaceInternalAgents } from "@/domain/agent/api";
import { listWorkspaceInternalAgentsMock } from "@/domain/agent/mock";
import type { WorkspaceInternalAgentRecord } from "@/domain/agent/model";
import {
  archiveTask,
  deleteTask,
  executeTask,
  fetchWorkspaceTaskFlow,
  restoreTask,
  updateTask,
  updateTaskStatus,
} from "@/domain/task/api";
import { TaskBoardView } from "@/domain/task/components";
import {
  useTaskKanbanColumns,
  useTaskOptions,
} from "@/domain/task/hooks";
import {
  archiveMockTask,
  deleteMockTask,
  executeMockTask,
  getMockWorkspaceTaskFlow,
  restoreMockTask,
  updateMockTask,
  updateMockTaskStatus,
} from "@/domain/task/mock/data";
import {
  moveTaskInColumnsByPriority,
  moveTaskInColumnsByStatus,
  quadrantIdForPriority,
  taskFlowErrorMessage,
  taskFlowStatusDisplayName,
  type KanbanColumn,
  type TaskBoardArchivedFilter,
  type TaskListItem,
  type TaskPriority,
  type TaskStatus,
  type TaskType,
} from "@/domain/task/model";
import {
  useTabPanelConfig,
  useWorkspaceSpaces,
} from "@/shared";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { DEFAULT_TAB_ID, useTabStore } from "@/store/tabStore";

const ROOT_PARENT_TASK_FILTER = "__ROOT__";
const EMPTY_RIGHT_PANEL_TABS: never[] = [];

export function TasksKanbanPage() {
  const { t } = useTranslation(["pages"]);
  const flowT = useCallback(
    (key: string, defaultValue: string) => t(`pages:tasks.taskFlows.${key}`, defaultValue),
    [t],
  );
  const [searchInput, setSearchInput] = useState("");
  const [debouncedSearch, setDebouncedSearch] = useState("");
  const [taskType, setTaskType] = useState<TaskType | "">("");
  const [priority, setPriority] = useState("");
  const [archivedFilter, setArchivedFilter] = useState<TaskBoardArchivedFilter>("active");
  const [selectedTaskCode, setSelectedTaskCode] = useState<string | null>(null);
  const [pendingTaskCode, setPendingTaskCode] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<TaskListItem | null>(null);
  const [deletePending, setDeletePending] = useState(false);
  const [workspaceInternalAgents, setWorkspaceInternalAgents] = useState<WorkspaceInternalAgentRecord[]>([]);
  const [workspaceFlowCode, setWorkspaceFlowCode] = useState("");

  const navigate = useNavigate();
  const activeTabId = useTabStore((state) => state.activeTabId ?? DEFAULT_TAB_ID);
  const updateRightPanelState = useTabStore((state) => state.updateRightPanelState);
  const toast = useToast();
  const { selectedPrimarySpace, selectedSecondarySpace } = useWorkspaceSpaces();
  const dataSource = getServiceDataSource("task");
  const agentDataSource = getServiceDataSource("agent");
  const activeWorkspace = selectedSecondarySpace ?? selectedPrimarySpace;
  const workspaceCode = activeWorkspace?.workspaceCode ?? "";
  const options = useTaskOptions(workspaceCode);

  useTabPanelConfig({ rightPanel: null, rightPanelTabs: EMPTY_RIGHT_PANEL_TABS });

  useEffect(() => {
    updateRightPanelState(activeTabId, { open: false });
  }, [activeTabId, updateRightPanelState]);

  useEffect(() => {
    if (!workspaceCode) {
      setWorkspaceInternalAgents([]);
      return;
    }

    const controller = new AbortController();
    const loadAgents = agentDataSource === "api"
      ? fetchWorkspaceInternalAgents(workspaceCode, controller.signal)
      : Promise.resolve(listWorkspaceInternalAgentsMock(workspaceCode));

    loadAgents
      .then((agents) => {
        if (!controller.signal.aborted) setWorkspaceInternalAgents(agents);
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        console.warn("[task] Internal agent avatars could not be loaded.", error);
        setWorkspaceInternalAgents([]);
      });

    return () => controller.abort();
  }, [agentDataSource, workspaceCode]);

  useEffect(() => {
    if (!workspaceCode) {
      setWorkspaceFlowCode("");
      return;
    }
    const controller = new AbortController();
    const loadFlows = async () => {
      try {
        setWorkspaceFlowCode("");
        const workspaceFlow = dataSource === "api"
          ? await fetchWorkspaceTaskFlow(workspaceCode, controller.signal)
          : getMockWorkspaceTaskFlow(workspaceCode);
        if (controller.signal.aborted) return;
        setWorkspaceFlowCode(workspaceFlow.flow.flowCode);
      } catch (error) {
        if (!controller.signal.aborted) {
          toast.error(taskFlowErrorMessage(error, flowT, "errors.load", "Task flows could not be loaded"));
        }
      }
    };
    void loadFlows();
    return () => controller.abort();
  }, [dataSource, flowT, toast, workspaceCode]);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedSearch(searchInput.trim());
    }, 280);

    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const taskQuery = useMemo(() => ({
    includeArchived: archivedFilter === "active" ? undefined : true,
    parentTaskCode: ROOT_PARENT_TASK_FILTER,
    priority: priority || undefined,
    search: debouncedSearch,
    taskType: taskType || undefined,
    workspaceCode,
  }), [archivedFilter, debouncedSearch, priority, taskType, workspaceCode]);

  const { columns, refresh } = useTaskKanbanColumns(taskQuery);
  const [optimisticColumns, setOptimisticColumns] = useState<KanbanColumn[] | null>(null);
  const internalAgentsByCode = useMemo(
    () => new Map(workspaceInternalAgents.map((agent) => [agent.agentCode, agent])),
    [workspaceInternalAgents],
  );

  useEffect(() => {
    setOptimisticColumns(null);
  }, [columns]);

  const displayedColumns = useMemo(() => (
    (optimisticColumns ?? columns).map((column) => ({
      ...column,
      title: taskFlowStatusDisplayName(
        { name: column.title, statusCode: column.status },
        flowT,
        workspaceFlowCode,
      ),
    }))
  ), [columns, flowT, optimisticColumns, workspaceFlowCode]);

  useEffect(() => {
    setSelectedTaskCode(null);
  }, [archivedFilter, taskType, workspaceCode]);

  const runTaskLifecycle = useCallback(async (
    task: TaskListItem,
    action: () => Promise<unknown>,
    successMessage: string,
    errorMessage: string,
  ) => {
    if (pendingTaskCode) return;
    setPendingTaskCode(task.taskCode);
    try {
      await action();
      refresh();
      toast.success(successMessage);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : errorMessage);
    } finally {
      setPendingTaskCode(null);
    }
  }, [pendingTaskCode, refresh, toast]);

  const handleArchiveTask = useCallback((task: TaskListItem) => {
    void runTaskLifecycle(
      task,
      () => dataSource === "api" ? archiveTask(task.taskCode) : Promise.resolve(archiveMockTask(task.taskCode)),
      t("pages:tasks.messages.archived", "Task {{code}} archived", { code: task.taskCode }),
      t("pages:tasks.errors.archive", "Task could not be archived"),
    );
  }, [dataSource, runTaskLifecycle, t]);

  const handleRestoreTask = useCallback((task: TaskListItem) => {
    void runTaskLifecycle(
      task,
      () => dataSource === "api" ? restoreTask(task.taskCode) : Promise.resolve(restoreMockTask(task.taskCode)),
      t("pages:tasks.messages.restored", "Task {{code}} restored", { code: task.taskCode }),
      t("pages:tasks.errors.restore", "Task could not be restored"),
    );
  }, [dataSource, runTaskLifecycle, t]);

  const handleExecuteTask = useCallback(async (task: TaskListItem) => {
    if (pendingTaskCode || task.archivedAt) return;
    setPendingTaskCode(task.taskCode);
    try {
      const result = dataSource === "api"
        ? await executeTask(task.taskCode)
        : executeMockTask(task.taskCode);
      refresh();
      toast.success(
        t("pages:tasks.messages.executionSubmitted", "Task {{code}} execution submitted", { code: result.taskCode }),
        { title: result.runCode },
      );
      navigate(`/chats?sessionCode=${encodeURIComponent(result.sessionCode)}&sourceTab=task`);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("pages:tasks.detail.errors.execution", "Task execution failed"));
    } finally {
      setPendingTaskCode(null);
    }
  }, [dataSource, navigate, pendingTaskCode, refresh, t, toast]);

  const handleDeleteTask = useCallback(async () => {
    const target = deleteTarget;
    if (!target || deletePending) return;
    setDeletePending(true);
    try {
      if (dataSource === "api") await deleteTask(target.taskCode);
      else deleteMockTask(target.taskCode);
      setDeleteTarget(null);
      refresh();
      toast.success(t("pages:tasks.messages.deleted", "Task {{code}} deleted", { code: target.taskCode }));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("pages:tasks.errors.delete", "Task could not be deleted"));
    } finally {
      setDeletePending(false);
    }
  }, [dataSource, deletePending, deleteTarget, refresh, t, toast]);

  const handleMoveTaskStatus = useCallback(async (task: TaskListItem, nextStatus: TaskStatus) => {
    if (pendingTaskCode || task.archivedAt || task.status === nextStatus) return;

    const baseColumns = optimisticColumns ?? columns;
    setPendingTaskCode(task.taskCode);
    setOptimisticColumns(moveTaskInColumnsByStatus(baseColumns, task, nextStatus));
    try {
      if (dataSource === "api") {
        await updateTaskStatus(task.taskCode, { status: nextStatus });
      } else {
        updateMockTaskStatus(task.taskCode, { status: nextStatus });
      }
      refresh();
      toast.success(t("pages:tasks.taskFlows.messages.statusMoved", "Task {{code}} moved", { code: task.taskCode }));
    } catch (error) {
      setOptimisticColumns(null);
      refresh();
      toast.error(taskFlowErrorMessage(error, flowT, "errors.statusNotInFlow", "Task status is unavailable in the current workflow"));
    } finally {
      setPendingTaskCode(null);
    }
  }, [columns, dataSource, flowT, optimisticColumns, pendingTaskCode, refresh, t, toast]);

  const handleMoveTaskPriority = useCallback(async (task: TaskListItem, nextPriority: TaskPriority) => {
    if (pendingTaskCode || task.archivedAt || task.priority === nextPriority) return;

    const baseColumns = optimisticColumns ?? columns;
    const quadrantId = quadrantIdForPriority(nextPriority);
    setPendingTaskCode(task.taskCode);
    setOptimisticColumns(moveTaskInColumnsByPriority(baseColumns, task, nextPriority));
    try {
      if (dataSource === "api") {
        await updateTask(task.taskCode, { priority: nextPriority });
      } else {
        updateMockTask(task.taskCode, { priority: nextPriority });
      }
      refresh();
      toast.success(
        t("pages:tasks.kanban.quadrants." + quadrantId + ".moved", "Task {{code}} moved", {
          code: task.taskCode,
        }),
      );
    } catch (error) {
      setOptimisticColumns(null);
      refresh();
      toast.error(error instanceof Error ? error.message : t("pages:tasks.kanban.errors.priority", "Task priority could not be updated"));
    } finally {
      setPendingTaskCode(null);
    }
  }, [columns, dataSource, optimisticColumns, pendingTaskCode, refresh, t, toast]);

  return (
    <>
      <TaskBoardView
        archivedFilter={archivedFilter}
        columns={displayedColumns}
        internalAgentsByCode={internalAgentsByCode}
        pendingTaskCode={pendingTaskCode}
        priorities={options.priorities}
        priority={priority}
        searchInput={searchInput}
        selectedTaskCode={selectedTaskCode}
        taskType={taskType}
        taskTypes={options.taskTypes}
        onArchiveTask={handleArchiveTask}
        onArchivedFilterChange={setArchivedFilter}
        onCreateTask={(preset) => {
          const target = preset?.priority
            ? `/tasks/new?priority=${encodeURIComponent(preset.priority)}`
            : "/tasks/new";
          navigate(target);
        }}
        onDeleteTask={setDeleteTarget}
        onExecuteTask={(task) => void handleExecuteTask(task)}
        onMoveTaskPriority={handleMoveTaskPriority}
        onMoveTaskStatus={handleMoveTaskStatus}
        onPriorityChange={setPriority}
        onRefresh={() => refresh()}
        onRestoreTask={handleRestoreTask}
        onSearchInputChange={setSearchInput}
        onSelectTask={(task) => {
          setSelectedTaskCode(task.taskCode);
          navigate(`/tasks/detail?taskCode=${encodeURIComponent(task.taskCode)}`);
        }}
        onTaskTypeChange={setTaskType}
      />

      <ConfirmDialog
        cancelText={t("pages:tasks.detail.confirm.cancel", "Cancel")}
        confirmText={t("pages:tasks.detail.confirm.delete", "Delete")}
        description={t("pages:tasks.detail.confirm.deleteDescription", "Task {{code}} and its execution result will be permanently deleted. This action cannot be undone.", { code: deleteTarget?.taskCode ?? "" })}
        open={Boolean(deleteTarget)}
        pending={deletePending}
        pendingText={t("pages:tasks.detail.confirm.deleting", "Deleting...")}
        title={t("pages:tasks.detail.confirm.deleteTitle", "Delete task")}
        onCancel={() => { if (!deletePending) setDeleteTarget(null); }}
        onConfirm={() => void handleDeleteTask()}
      />
    </>
  );
}
