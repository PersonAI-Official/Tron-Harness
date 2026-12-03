import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CircleDot,
  Folder,
  GitBranch,
  LoaderCircle,
  Pause,
  Plus,
  RefreshCw,
  Sparkles,
  Square,
  SquareTerminal,
  Target,
  Terminal,
  X,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useChatEffectiveSkillsQuery } from "@/domain/chat/hooks/useChatInputSuggestions";
import { useSessionApplications } from "@/domain/chat/hooks/useSessionApplications";
import type {
  ChatSession,
  ChatSessionGoalCommand,
  ChatSessionGoalStatus,
  ChatSessionGoalView,
  ChatSessionTodo,
  ChatSessionTodoPriority,
  ChatSessionTodoStatus,
  SetChatSessionGoalInput,
  UpdateChatSessionGoalInput,
} from "@/domain/chat/model";
import { useSessionActivityStore, type SessionActivatedSkill } from "@/domain/chat/overview/sessionActivityStore";
import type { SessionRuntimeProcessesState } from "@/domain/chat/overview/useSessionRuntimeProcesses";
import { canClearGoalStatus, canStartNewGoalFromStatus, isEditableGoalStatus } from "@/domain/chat/model/goalStatusState";
import { cn } from "@/shared/lib/utils";
import { ShinyText } from "@/shared/motion";

const EMPTY_ACTIVATED_SKILLS: SessionActivatedSkill[] = [];
const HOVER_REVEAL_CLASS = "opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100";

export interface OverviewQueryStatus {
  loading?: boolean;
  error?: unknown;
  retry?: () => void;
}

type BadgeToneName = "secondary" | "info" | "success" | "warning" | "error";

function goalStatusTone(status: ChatSessionGoalStatus): BadgeToneName {
  if (status === "BLOCKED") return "warning";
  if (status === "COMPLETED") return "success";
  return "secondary";
}

function todoStatusTone(status: ChatSessionTodoStatus): BadgeToneName {
  if (status === "completed") return "success";
  if (status === "cancelled") return "secondary";
  if (status === "in_progress") return "info";
  return "secondary";
}

function todoPriorityTone(priority: ChatSessionTodoPriority): BadgeToneName {
  if (priority === "high") return "warning";
  return "secondary";
}

function todoStatusDotClass(status: ChatSessionTodoStatus) {
  if (status === "in_progress") return "bg-[var(--color-focus-ring)]";
  if (status === "completed") return "bg-[var(--color-success)]";
  if (status === "cancelled") return "bg-[var(--color-outline-variant)]";
  return "bg-[var(--color-outline)]";
}

function isFoldedTodo(todo: ChatSessionTodo) {
  return todo.status === "completed" || todo.status === "cancelled";
}

function parseGoalMaxRunsDraft(value: string, fallback: number) {
  const parsed = Number.parseInt(value, 10);
  return Number.isFinite(parsed) ? Math.max(1, parsed) : fallback;
}

function goalVerdictLabel(value: string | null | undefined, translate: (key: string) => string) {
  const normalized = value?.trim().toUpperCase();
  if (!normalized) return translate("chat.shortTermMemory.goalVerdicts.UNKNOWN");
  if (normalized === "CONTINUE") return translate("chat.shortTermMemory.goalVerdicts.CONTINUE");
  if (normalized === "COMPLETE" || normalized === "COMPLETED") return translate("chat.shortTermMemory.goalVerdicts.COMPLETED");
  if (normalized === "BLOCKED") return translate("chat.shortTermMemory.goalVerdicts.BLOCKED");
  if (normalized === "NEEDS_USER_INPUT") return translate("chat.shortTermMemory.goalVerdicts.NEEDS_USER_INPUT");
  if (normalized === "FAILED" || normalized === "ERROR") return translate("chat.shortTermMemory.goalVerdicts.FAILED");
  return value?.trim() ?? normalized;
}

function directoryName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.at(-1) ?? path;
}

function compactPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  if (parts.length <= 2) return path;
  return parts.slice(-2).join("/");
}

function singleLineCommand(command: string): string {
  return command.replace(/\s+/g, " ").trim();
}

function openManualTerminalInDirectory(workspace: {
  name: string;
  path: string;
  directoryCode?: string | null;
  appCode?: string | null;
}) {
  window.dispatchEvent(
    new CustomEvent("tron:open-manual-terminal", {
      detail: workspace,
    }),
  );
}

function OverviewSection({
  title,
  icon,
  badge,
  defaultOpen = true,
  children,
}: {
  title: ReactNode;
  icon: ReactNode;
  badge?: ReactNode;
  defaultOpen?: boolean;
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(defaultOpen);
  return (
    <section>
      <button
        type="button"
        className="group flex w-full min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 text-left transition hover:bg-[var(--color-hover-surface)]/70"
        aria-expanded={expanded}
        onClick={() => setExpanded((current) => !current)}
      >
        <span className="shrink-0 text-[var(--color-on-surface-variant)]">{icon}</span>
        <span className="min-w-0 flex-1 truncate text-xs font-medium text-[var(--color-on-surface)]">{title}</span>
        {badge ? <span className="shrink-0">{badge}</span> : null}
        {expanded
          ? <ChevronDown className={cn("size-3.5 shrink-0 text-[var(--color-on-surface-variant)]", HOVER_REVEAL_CLASS, "group-focus-visible:opacity-100")} aria-hidden="true" />
          : <ChevronRight className={cn("size-3.5 shrink-0 text-[var(--color-on-surface-variant)]", HOVER_REVEAL_CLASS, "group-focus-visible:opacity-100")} aria-hidden="true" />}
      </button>
      {expanded ? <div className="pb-1.5 pl-7 pr-1.5 pt-0.5">{children}</div> : null}
    </section>
  );
}

function smallActionBtn() {
  return "inline-flex h-6 items-center rounded-md bg-[var(--color-surface-container)]/70 px-2 text-[11px] font-medium text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] disabled:pointer-events-none disabled:opacity-50";
}

export function ChatSessionOverviewPanel({
  open,
  onClose,
  session,
  agentCode,
  workspaceCode,
  runActive,
  goal,
  goalBusy,
  goalStatus,
  todos,
  runtimeProcesses,
  onCancelGoal,
  onClearGoal,
  onCreateGoal,
  onPauseGoal,
  onResumeGoal,
  onUpdateGoal,
}: {
  open: boolean;
  onClose: () => void;
  session?: ChatSession | null;
  agentCode?: string;
  workspaceCode?: string;
  runActive: boolean;
  goal?: ChatSessionGoalView | null;
  goalBusy?: boolean;
  goalStatus?: OverviewQueryStatus;
  todos?: ChatSessionTodo[];
  todosStatus?: OverviewQueryStatus;
  runtimeProcesses: SessionRuntimeProcessesState;
  onCancelGoal?: (input: ChatSessionGoalCommand) => Promise<boolean> | boolean;
  onClearGoal?: (input: ChatSessionGoalCommand) => Promise<boolean> | boolean;
  onCreateGoal?: (input: SetChatSessionGoalInput) => Promise<boolean> | boolean;
  onPauseGoal?: (input: ChatSessionGoalCommand) => Promise<boolean> | boolean;
  onResumeGoal?: (input: ChatSessionGoalCommand) => Promise<boolean> | boolean;
  onUpdateGoal?: (input: UpdateChatSessionGoalInput) => Promise<boolean> | boolean;
}) {
  const { t } = useTranslation("pages");
  const sessionCode = session?.sessionCode ?? "";

  // Goal inline form state
  const [creatingGoal, setCreatingGoal] = useState(false);
  const [editingGoal, setEditingGoal] = useState(false);
  const [goalDraft, setGoalDraft] = useState("");
  const [goalMaxRunsDraft, setGoalMaxRunsDraft] = useState("20");
  const syncedGoalSourceRef = useRef<string | null>(null);
  const goalDraftSource = useMemo(() => JSON.stringify({
    goalCode: goal?.goal.goalCode ?? "",
    maxRuns: goal?.goal.maxRuns ?? 0,
    objective: goal?.goal.objectiveMarkdown ?? "",
    sessionCode,
  }), [goal?.goal.goalCode, goal?.goal.maxRuns, goal?.goal.objectiveMarkdown, sessionCode]);

  useEffect(() => {
    setCreatingGoal(false);
    setEditingGoal(false);
  }, [sessionCode]);

  useEffect(() => {
    if (creatingGoal || editingGoal) return;
    if (syncedGoalSourceRef.current === goalDraftSource) return;
    syncedGoalSourceRef.current = goalDraftSource;
    setGoalDraft(goal?.goal.objectiveMarkdown ?? "");
    setGoalMaxRunsDraft(goal ? String(goal.goal.maxRuns) : "20");
  }, [creatingGoal, editingGoal, goal, goalDraftSource]);

  const applicationsQuery = useSessionApplications(
    sessionCode,
    open && Boolean(sessionCode),
    `${session?.lastRunCode ?? ""}:${session?.lastRunStatus ?? ""}`,
  );

  const assistantCode = session?.sourceCode?.startsWith("__assistant:")
    ? session.sourceCode.slice("__assistant:".length)
    : undefined;
  const effectiveSkillsQuery = useChatEffectiveSkillsQuery(
    agentCode,
    sessionCode || undefined,
    assistantCode,
    workspaceCode ?? session?.workspaceCode ?? undefined,
  );
  const activatedSkills = useSessionActivityStore(
    (state) => (sessionCode ? state.activatedSkills[sessionCode] : undefined) ?? EMPTY_ACTIVATED_SKILLS,
  );

  const availableSkills = effectiveSkillsQuery.data?.skills ?? [];
  const skillNames = useMemo(() => {
    const seen = new Set<string>();
    const merged: string[] = [];
    for (const skill of activatedSkills) {
      if (skill.name && !seen.has(skill.name)) {
        seen.add(skill.name);
        merged.push(skill.name);
      }
    }
    for (const skill of availableSkills) {
      if (skill.name && !seen.has(skill.name)) {
        seen.add(skill.name);
        merged.push(skill.name);
      }
    }
    return merged;
  }, [activatedSkills, availableSkills]);

  const activeTodos = (todos ?? []).filter((item) => !isFoldedTodo(item));
  const foldedTodoCount = (todos ?? []).length - activeTodos.length;

  const canCreateGoal = Boolean(sessionCode && onCreateGoal && (!goal || canStartNewGoalFromStatus(goal.goal.status)));
  const canEditGoal = Boolean(goal && onUpdateGoal && isEditableGoalStatus(goal.goal.status));
  const goalStatusLabel = goal ? t(`chat.shortTermMemory.goalStatuses.${goal.goal.status}`) : "";
  const goalIsRunning = Boolean(goal?.goal.status === "ACTIVE" && runActive);

  async function handleSaveNewGoal() {
    if (!sessionCode || !onCreateGoal) return;
    const objective = goalDraft.trim();
    if (!objective) return;
    const saved = await onCreateGoal({
      sessionCode,
      objective,
      maxRuns: parseGoalMaxRunsDraft(goalMaxRunsDraft, 20),
    });
    if (saved !== false) {
      setGoalDraft("");
      setGoalMaxRunsDraft("20");
      setCreatingGoal(false);
    }
  }

  async function handleSaveEditedGoal() {
    if (!goal || !onUpdateGoal) return;
    const objective = goalDraft.trim();
    if (!objective) return;
    const saved = await onUpdateGoal({
      sessionCode: goal.goal.sessionCode,
      goalCode: goal.goal.goalCode,
      objective,
      maxRuns: parseGoalMaxRunsDraft(goalMaxRunsDraft, goal.goal.maxRuns),
    });
    if (saved !== false) setEditingGoal(false);
  }

  function startCreateGoal() {
    setGoalDraft("");
    setGoalMaxRunsDraft("20");
    setEditingGoal(false);
    setCreatingGoal(true);
  }

  function startEditGoal() {
    setGoalDraft(goal?.goal.objectiveMarkdown ?? "");
    setGoalMaxRunsDraft(goal ? String(goal.goal.maxRuns) : "20");
    setCreatingGoal(false);
    setEditingGoal(true);
  }

  if (!open) return null;

  const { commands, terminals, totalRunningCount } = runtimeProcesses;
  const sortedTerminals = [...terminals].sort((a, b) => Number(b.running) - Number(a.running));

  const directories = applicationsQuery.data.directories ?? [];
  const applications = [...applicationsQuery.data.applications].sort(
    (left, right) => Number(right.isPrimary) - Number(left.isPrimary),
  );
  const standaloneDirInfo = applicationsQuery.data.workingDirectoryInfo ?? null;
  const standaloneDirPath = standaloneDirInfo?.workingDirectory ?? applicationsQuery.data.workingDirectory ?? null;
  const hasDirectoryContext = directories.length > 0 || applications.length > 0 || Boolean(standaloneDirPath);
  const directoryBadgeCount = directories.length > 1 ? directories.length : applications.length > 1 ? applications.length : 0;

  return (
    <aside
      aria-label={t("chat.overview.title")}
      data-testid="chat-session-overview-panel"
      className="absolute right-3 top-3 z-20 flex max-h-[calc(100%-1.5rem)] w-[18.5rem] max-w-[calc(100%-1.5rem)] flex-col overflow-hidden rounded-xl border border-[var(--color-outline-variant)]/70 bg-[var(--color-elevated-surface)]/95 text-[var(--color-on-surface)] shadow-lg backdrop-blur-md"
    >
      <header className="flex shrink-0 items-center justify-between gap-2 px-3 pb-1 pt-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <span className="truncate text-xs font-medium text-[var(--color-on-surface-variant)]">{t("chat.overview.title")}</span>
          {totalRunningCount > 0 ? (
            <Badge className="h-4 gap-1 rounded-full px-1.5 text-[10px]" variant="info">
              <span className="size-1.5 rounded-full bg-emerald-500 animate-pulse" aria-hidden="true" />
              {totalRunningCount}
            </Badge>
          ) : null}
        </div>
        <div className="flex shrink-0 items-center gap-0.5">
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            className="size-6 text-[var(--color-on-surface-variant)]"
            aria-label={t("chat.overview.refresh")}
            title={t("chat.overview.refresh")}
            onClick={() => {
              void runtimeProcesses.refresh();
              applicationsQuery.retry();
              goalStatus?.retry?.();
              void effectiveSkillsQuery.refetch();
            }}
          >
            <RefreshCw className={cn("size-3.5", runtimeProcesses.loading && "animate-spin")} />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            className="size-6 text-[var(--color-on-surface-variant)]"
            aria-label={t("chat.overview.close")}
            title={t("chat.overview.close")}
            onClick={onClose}
          >
            <X className="size-3.5" />
          </Button>
        </div>
      </header>

      <div className="min-h-0 flex-1 space-y-0.5 overflow-y-auto overscroll-y-contain px-1.5 pb-2 text-xs">
        {/* 1. 目标（默认展开） */}
        <OverviewSection
          title={t("chat.shortTermMemory.goal")}
          defaultOpen
          icon={goalIsRunning
            ? <LoaderCircle className="size-3.5 animate-spin text-[var(--color-focus-ring)]" />
            : <Target className="size-3.5" />}
          badge={goal ? (
            <Badge className="h-4 rounded px-1.5 text-[10px]" variant={goalStatusTone(goal.goal.status)}>
              {goalStatusLabel}
            </Badge>
          ) : null}
        >
          {!goal && goalStatus?.loading ? (
            <p className="inline-flex items-center gap-1.5 text-[var(--color-on-surface-variant)]">
              <LoaderCircle className="size-3 animate-spin" />
              <ShinyText>{t("chat.shortTermMemory.loadingGoal")}</ShinyText>
            </p>
          ) : !goal && goalStatus?.error ? (
            <div className="flex items-center justify-between gap-2 text-[var(--color-error)]">
              <span className="inline-flex items-center gap-1"><CircleAlert className="size-3" />{t("chat.shortTermMemory.loadFailed")}</span>
              {goalStatus.retry ? <button type="button" className={smallActionBtn()} onClick={goalStatus.retry}>{t("chat.shortTermMemory.retry")}</button> : null}
            </div>
          ) : creatingGoal || editingGoal ? (
            <div className="space-y-2">
              <textarea
                className="min-h-20 w-full resize-y rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] px-2 py-1.5 text-xs text-[var(--color-on-surface)] outline-none focus:border-[var(--color-primary)]"
                disabled={goalBusy}
                placeholder={t("chat.shortTermMemory.goalPlaceholder")}
                value={goalDraft}
                onChange={(event) => setGoalDraft(event.target.value)}
              />
              <div className="flex items-center justify-between gap-2">
                <label className="flex items-center gap-1.5 text-[11px] text-[var(--color-on-surface-variant)]">
                  <span>{t("chat.shortTermMemory.goalMaxRuns")}</span>
                  <input
                    className="h-6 w-14 rounded border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] px-1.5 text-xs text-[var(--color-on-surface)] outline-none focus:border-[var(--color-primary)]"
                    disabled={goalBusy}
                    type="text"
                    inputMode="numeric"
                    value={goalMaxRunsDraft}
                    onChange={(event) => { if (/^\d*$/.test(event.target.value)) setGoalMaxRunsDraft(event.target.value); }}
                  />
                </label>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    className={smallActionBtn()}
                    disabled={goalBusy || !goalDraft.trim() || !goalMaxRunsDraft || Number(goalMaxRunsDraft) < 1}
                    onClick={() => void (creatingGoal ? handleSaveNewGoal() : handleSaveEditedGoal())}
                  >
                    {goalBusy ? t("chat.shortTermMemory.savingGoal") : t(creatingGoal ? "chat.shortTermMemory.setGoal" : "chat.shortTermMemory.saveGoal")}
                  </button>
                  <button
                    type="button"
                    className={smallActionBtn()}
                    disabled={goalBusy}
                    onClick={() => { setCreatingGoal(false); setEditingGoal(false); }}
                  >
                    {t("chat.shortTermMemory.cancelEditGoal")}
                  </button>
                </div>
              </div>
            </div>
          ) : goal ? (
            <div className="space-y-2">
              <p className="max-h-24 overflow-y-auto whitespace-pre-wrap break-words leading-relaxed text-[var(--color-on-surface)]">
                {goal.goal.objectiveMarkdown}
              </p>
              <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-[var(--color-on-surface-variant)]">
                <span>{goalVerdictLabel(goal.goal.lastVerdict, t)}</span>
                <span>{t("chat.shortTermMemory.goalRunCount", { used: goal.goal.runsUsed, max: goal.goal.maxRuns })}</span>
              </div>
              {goal.goal.status === "BLOCKED" && goal.goal.blockedReason ? (
                <div className="border-l-2 border-[var(--color-warning)] pl-2 text-[11px] text-[var(--color-on-surface)]">
                  <div className="font-medium text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.blockedReason")}</div>
                  <div className="break-words">{goal.goal.blockedReason}</div>
                </div>
              ) : null}
              {goal.goal.status === "BLOCKED" && goal.goal.requiredUserInput ? (
                <div className="border-l-2 border-[var(--color-warning)] pl-2 text-[11px] text-[var(--color-on-surface)]">
                  <div className="font-medium text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.requiredUserInput")}</div>
                  <div className="break-words">{goal.goal.requiredUserInput}</div>
                </div>
              ) : null}
              <div className="flex flex-wrap items-center gap-1 pt-0.5">
                {canEditGoal ? <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={startEditGoal}>{t("chat.shortTermMemory.editGoal")}</button> : null}
                {goal.goal.status === "ACTIVE" && onPauseGoal ? (
                  <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={() => void onPauseGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                    <Pause className="mr-1 size-3" />{t("chat.shortTermMemory.pauseGoal")}
                  </button>
                ) : null}
                {(goal.goal.status === "PAUSED" || goal.goal.status === "BLOCKED") && onResumeGoal ? (
                  <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={() => void onResumeGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                    <CircleDot className="mr-1 size-3" />{t("chat.shortTermMemory.resumeGoal")}
                  </button>
                ) : null}
                {isEditableGoalStatus(goal.goal.status) && onCancelGoal ? (
                  <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={() => void onCancelGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                    {t("chat.shortTermMemory.cancelGoal")}
                  </button>
                ) : null}
                {canClearGoalStatus(goal.goal.status) && onClearGoal ? (
                  <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={() => void onClearGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                    {t("chat.shortTermMemory.clearGoal")}
                  </button>
                ) : null}
                {canCreateGoal ? (
                  <button type="button" className={smallActionBtn()} disabled={goalBusy} onClick={startCreateGoal}>
                    {t("chat.shortTermMemory.newGoal")}
                  </button>
                ) : null}
              </div>
            </div>
          ) : (
            <div className="group flex items-center justify-between gap-2 rounded-md px-1.5 py-0.5 transition hover:bg-[var(--color-hover-surface)]/50">
              <span className="text-[11px] text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.noGoal")}</span>
              {canCreateGoal ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  className={cn("size-6 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]", HOVER_REVEAL_CLASS)}
                  aria-label={t("chat.shortTermMemory.setGoal")}
                  title={t("chat.shortTermMemory.setGoal")}
                  disabled={goalBusy}
                  onClick={startCreateGoal}
                >
                  <Plus className="size-3.5" aria-hidden="true" />
                </Button>
              ) : null}
            </div>
          )}

          {(todos ?? []).length > 0 ? (
            <div className="mt-2 space-y-1 pt-1">
              <div className="flex items-center justify-between text-[11px] font-medium text-[var(--color-on-surface-variant)]">
                <span>{t("chat.shortTermMemory.todo")}</span>
                {activeTodos.length > 0 ? (
                  <span>{t("chat.shortTermMemory.activeTodoCount", { count: activeTodos.length })}</span>
                ) : null}
              </div>
              {activeTodos.map((todo) => (
                <div key={todo.todoCode} className="flex items-center gap-1.5 py-0.5" title={todo.content}>
                  <span className={cn("size-1.5 shrink-0 rounded-full", todoStatusDotClass(todo.status))} aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate text-[11px] text-[var(--color-on-surface)]">{todo.content}</span>
                  <Badge className="h-4 rounded px-1 text-[10px]" variant={todoStatusTone(todo.status)}>
                    {t(`chat.shortTermMemory.todoStatuses.${todo.status}`)}
                  </Badge>
                  {todo.priority === "high" ? (
                    <Badge className="h-4 rounded px-1 text-[10px]" variant={todoPriorityTone(todo.priority)}>
                      {t(`chat.shortTermMemory.todoPriorities.${todo.priority}`)}
                    </Badge>
                  ) : null}
                </div>
              ))}
              {foldedTodoCount > 0 ? (
                <div className="text-[10px] text-[var(--color-on-surface-variant)]">
                  {t("chat.shortTermMemory.foldedTodoCount", { count: foldedTodoCount })}
                </div>
              ) : null}
            </div>
          ) : null}
        </OverviewSection>

        {/* 2. 工作目录（默认展开，不展示全路径，每项右侧提供打开终端按钮） */}
        {hasDirectoryContext ? (
          <OverviewSection
            title={t("chat.overview.workspaceAndBranch")}
            defaultOpen
            icon={<Folder className="size-3.5" />}
            badge={directoryBadgeCount > 1 ? (
              <Badge className="h-4 rounded px-1.5 text-[10px]" variant="secondary">{directoryBadgeCount}</Badge>
            ) : null}
          >
            {directories.length > 0 ? (
              <div className="space-y-0.5">
                {directories.map((dir) => {
                  const subdirs = dir.subdirectories ?? [];
                  const branch = dir.branchName ?? (dir.status === "Ready" && dir.headCommit ? t("chat.applications.detached", { commit: dir.headCommit.slice(0, 8) }) : null);
                  const kind = dir.status === "MissingDirectory" || dir.status === "Unavailable"
                    ? t("chat.applications.unknown")
                    : dir.isWorktree
                      ? t("chat.applications.worktree")
                      : dir.status === "Ready"
                        ? t("chat.applications.local")
                        : dir.status === "NotGit" && subdirs.length > 0
                          ? null
                          : t(`chat.applications.status.${dir.status}`);
                  return (
                    <div key={`${dir.directoryCode ?? ""}:${dir.appCode ?? ""}:${dir.path}`} className="space-y-0.5">
                      <div className="group flex items-center gap-2 rounded-md px-1.5 py-1 transition hover:bg-[var(--color-hover-surface)]/50">
                        <div className="min-w-0 flex-1">
                          <div className="truncate font-medium text-[var(--color-on-surface)]" title={dir.path}>
                            {dir.name}
                          </div>
                          {branch || kind ? (
                            <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-[var(--color-on-surface-variant)]">
                              {branch ? (
                                <span className="inline-flex min-w-0 items-center gap-1 font-mono text-[var(--color-on-surface)]">
                                  <GitBranch className="size-3 shrink-0" aria-hidden="true" />
                                  <span className="truncate">{branch}</span>
                                </span>
                              ) : null}
                              {kind ? <span>{kind}</span> : null}
                            </div>
                          ) : null}
                        </div>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          className={cn("size-6 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]", HOVER_REVEAL_CLASS)}
                          aria-label={t("chat.overview.openDirectoryTerminal")}
                          title={t("chat.overview.openDirectoryTerminal")}
                          onClick={() => openManualTerminalInDirectory({
                            name: dir.name,
                            path: dir.path,
                            directoryCode: dir.directoryCode,
                            appCode: dir.appCode,
                          })}
                        >
                          <SquareTerminal className="size-3.5" aria-hidden="true" />
                        </Button>
                      </div>
                      {subdirs.length > 0 ? (
                        <div className="space-y-0.5 pl-3">
                          {subdirs.map((sub) => {
                            const subBranch = sub.branchName ?? (sub.status === "Ready" && sub.headCommit ? t("chat.applications.detached", { commit: sub.headCommit.slice(0, 8) }) : null);
                            const subKind = sub.isWorktree ? t("chat.applications.worktree") : t("chat.applications.local");
                            return (
                              <div key={sub.path} className="group flex items-center gap-2 rounded-md px-1.5 py-1 transition hover:bg-[var(--color-hover-surface)]/50">
                                <div className="min-w-0 flex-1">
                                  <div className="truncate text-[11px] font-medium text-[var(--color-on-surface)]" title={sub.path}>
                                    {sub.name}
                                  </div>
                                  <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[10px] text-[var(--color-on-surface-variant)]">
                                    {subBranch ? (
                                      <span className="inline-flex min-w-0 items-center gap-1 font-mono text-[var(--color-on-surface)]">
                                        <GitBranch className="size-2.5 shrink-0" aria-hidden="true" />
                                        <span className="truncate">{subBranch}</span>
                                      </span>
                                    ) : null}
                                    <span>{subKind}</span>
                                  </div>
                                </div>
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="icon-sm"
                                  className={cn("size-6 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]", HOVER_REVEAL_CLASS)}
                                  aria-label={t("chat.overview.openDirectoryTerminal")}
                                  title={t("chat.overview.openDirectoryTerminal")}
                                  onClick={() => openManualTerminalInDirectory({
                                    name: sub.name,
                                    path: sub.path,
                                    directoryCode: dir.directoryCode,
                                    appCode: dir.appCode,
                                  })}
                                >
                                  <SquareTerminal className="size-3.5" aria-hidden="true" />
                                </Button>
                              </div>
                            );
                          })}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ) : applications.length > 0 ? (
              <div className="space-y-0.5">
                {applications.map((app) => {
                  const appKey = `${app.appCode}:${app.configuredDirectory}`;
                  const targetPath = app.workingDirectory ?? app.configuredDirectory;
                  const branch = app.branchName ?? (app.status === "Ready" && app.headCommit ? t("chat.applications.detached", { commit: app.headCommit.slice(0, 8) }) : null);
                  const kind = app.status === "MissingDirectory" || app.status === "Unavailable"
                    ? t("chat.applications.unknown")
                    : app.isWorktree ? t("chat.applications.worktree") : t("chat.applications.local");
                  return (
                    <div key={appKey} className="group flex items-center gap-2 rounded-md px-1.5 py-1 transition hover:bg-[var(--color-hover-surface)]/50">
                      <div className="min-w-0 flex-1">
                        <div className="truncate font-medium text-[var(--color-on-surface)]" title={targetPath}>
                          {app.appName}
                        </div>
                        <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-[var(--color-on-surface-variant)]">
                          {branch ? (
                            <span className="inline-flex min-w-0 items-center gap-1 font-mono text-[var(--color-on-surface)]">
                              <GitBranch className="size-3 shrink-0" aria-hidden="true" />
                              <span className="truncate">{branch}</span>
                            </span>
                          ) : null}
                          <span>{kind}</span>
                        </div>
                      </div>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        className={cn("size-6 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]", HOVER_REVEAL_CLASS)}
                        aria-label={t("chat.overview.openDirectoryTerminal")}
                        title={t("chat.overview.openDirectoryTerminal")}
                        onClick={() => openManualTerminalInDirectory({
                          name: app.appName,
                          path: targetPath,
                          appCode: app.appCode,
                        })}
                      >
                        <SquareTerminal className="size-3.5" aria-hidden="true" />
                      </Button>
                    </div>
                  );
                })}
              </div>
            ) : standaloneDirPath ? (
              <div className="group flex items-center gap-2 rounded-md px-1.5 py-1 transition hover:bg-[var(--color-hover-surface)]/50">
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="truncate font-medium text-[var(--color-on-surface)]" title={standaloneDirPath}>
                    {directoryName(standaloneDirPath)}
                  </div>
                  {standaloneDirInfo ? (
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                      {standaloneDirInfo.branchName || standaloneDirInfo.headCommit ? (
                        <span className="inline-flex items-center gap-1 rounded bg-[var(--color-surface-container)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--color-on-surface)]">
                          <GitBranch className="size-2.5 shrink-0" aria-hidden="true" />
                          <span>
                            {standaloneDirInfo.branchName ?? t("chat.applications.detached", { commit: standaloneDirInfo.headCommit?.slice(0, 8) ?? "" })}
                          </span>
                        </span>
                      ) : null}
                      {standaloneDirInfo.isWorktree ? (
                        <Badge className="h-4 rounded px-1 text-[10px]" variant="secondary">{t("chat.applications.worktree")}</Badge>
                      ) : null}
                      {standaloneDirInfo.status !== "Ready" ? (
                        <span className="text-[10px] text-[var(--color-on-surface-variant)]">{t(`chat.applications.status.${standaloneDirInfo.status}`)}</span>
                      ) : null}
                    </div>
                  ) : null}
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  className={cn("size-6 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]", HOVER_REVEAL_CLASS)}
                  aria-label={t("chat.overview.openDirectoryTerminal")}
                  title={t("chat.overview.openDirectoryTerminal")}
                  onClick={() => openManualTerminalInDirectory({
                    name: directoryName(standaloneDirPath),
                    path: standaloneDirPath,
                  })}
                >
                  <SquareTerminal className="size-3.5" aria-hidden="true" />
                </Button>
              </div>
            ) : null}
          </OverviewSection>
        ) : null}

        {/* 3. 后台命令与终端（默认折叠） */}
        <OverviewSection
          title={t("chat.overview.backgroundCommandsAndTerminals")}
          defaultOpen={false}
          icon={<Terminal className="size-3.5" />}
          badge={totalRunningCount > 0 ? (
            <Badge className="h-4 gap-1 rounded px-1.5 text-[10px]" variant="info">
              <span className="size-1.5 rounded-full bg-emerald-500 animate-pulse" aria-hidden="true" />
              {t("chat.overview.runningCount", { count: totalRunningCount })}
            </Badge>
          ) : null}
        >
          {commands.length === 0 && sortedTerminals.length === 0 ? (
            <p className="text-[11px] text-[var(--color-on-surface-variant)]">{t("chat.overview.noBackgroundRuntime")}</p>
          ) : (
            <div className="space-y-2">
              {commands.length > 0 ? (
                <div className="space-y-1">
                  <div className="text-[10px] font-semibold uppercase tracking-wide text-[var(--color-on-surface-variant)]">
                    {t("chat.overview.asyncCommands")} ({commands.length})
                  </div>
                  {commands.map((item) => {
                    const stopping = Boolean(runtimeProcesses.stoppingCommandIds[item.taskId]);
                    const cmdText = singleLineCommand(item.command);
                    return (
                      <div
                        key={item.taskId}
                        className="group flex items-center gap-2 rounded-md bg-[var(--color-surface-container)]/45 px-2 py-1.5"
                      >
                        <span className="size-1.5 shrink-0 rounded-full bg-emerald-500 animate-pulse" aria-hidden="true" />
                        <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--color-on-surface)]" title={item.command}>
                          {cmdText}
                        </span>
                        <button
                          type="button"
                          disabled={stopping}
                          onClick={() => void runtimeProcesses.stopCommand(item.taskId)}
                          className={cn(
                            "inline-flex h-6 shrink-0 items-center gap-1 rounded px-1.5 text-[10px] font-medium text-destructive transition hover:bg-destructive/10 disabled:opacity-50",
                            !stopping && HOVER_REVEAL_CLASS,
                          )}
                        >
                          <Square className="size-2.5 fill-current" aria-hidden="true" />
                          <span>{stopping ? t("chat.management.backgroundCommands.stopping") : t("chat.management.backgroundCommands.stop")}</span>
                        </button>
                      </div>
                    );
                  })}
                </div>
              ) : null}

              {sortedTerminals.length > 0 ? (
                <div className="space-y-1">
                  <div className="text-[10px] font-semibold uppercase tracking-wide text-[var(--color-on-surface-variant)]">
                    {t("chat.overview.agentTerminals")} ({sortedTerminals.length})
                  </div>
                  {sortedTerminals.map((item) => {
                    const stopping = Boolean(runtimeProcesses.stoppingTerminalIds[item.terminalId]);
                    const cmdDisplay = [item.command, ...item.args].join(" ");
                    return (
                      <div
                        key={item.terminalId}
                        className="group flex items-center gap-2 rounded-md bg-[var(--color-surface-container)]/45 px-2 py-1.5"
                      >
                        <span
                          className={cn(
                            "size-1.5 shrink-0 rounded-full",
                            item.running ? "bg-emerald-500 animate-pulse" : "bg-[var(--color-outline)]",
                          )}
                          aria-hidden="true"
                        />
                        <button
                          type="button"
                          className="min-w-0 flex-1 text-left transition hover:opacity-80"
                          title={t("chat.overview.clickToViewTerminal")}
                          onClick={() => runtimeProcesses.openTerminal(item.terminalId)}
                        >
                          <div className="truncate font-mono text-[11px] font-medium text-[var(--color-on-surface)]" title={cmdDisplay}>
                            {cmdDisplay}
                          </div>
                          <div className="truncate text-[10px] text-[var(--color-on-surface-variant)]">
                            {t(item.running ? "agentTerminal.running" : "agentTerminal.exited")}
                            {item.exitCode != null ? ` (${item.exitCode})` : ""} · {compactPath(item.cwd)}
                          </div>
                        </button>
                        <div className={cn("flex shrink-0 items-center gap-1", !stopping && HOVER_REVEAL_CLASS)}>
                          <button
                            type="button"
                            onClick={() => runtimeProcesses.openTerminal(item.terminalId)}
                            className="inline-flex h-6 items-center rounded px-1.5 text-[10px] font-medium text-[var(--color-on-surface)] transition hover:bg-[var(--color-hover-surface)]"
                          >
                            {t("chat.overview.view")}
                          </button>
                          {item.running ? (
                            <button
                              type="button"
                              disabled={stopping}
                              onClick={() => void runtimeProcesses.stopTerminal(item.terminalId)}
                              className="inline-flex h-6 items-center gap-1 rounded px-1.5 text-[10px] font-medium text-destructive transition hover:bg-destructive/10 disabled:opacity-50"
                            >
                              <Square className="size-2.5 fill-current" aria-hidden="true" />
                              <span>{t("agentTerminal.stop")}</span>
                            </button>
                          ) : null}
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : null}
            </div>
          )}
        </OverviewSection>

        {/* 4. 生效技能（默认折叠，展开直接显示技能名列表） */}
        {skillNames.length > 0 ? (
          <OverviewSection
            title={t("chat.overview.effectiveSkills")}
            defaultOpen={false}
            icon={<Sparkles className="size-3.5" />}
            badge={<Badge className="h-4 rounded px-1.5 text-[10px]" variant="secondary">{skillNames.length}</Badge>}
          >
            <ul className="max-h-48 space-y-1 overflow-y-auto pr-1">
              {skillNames.map((name) => (
                <li
                  key={name}
                  className="break-all font-mono text-[11px] leading-4 text-[var(--color-on-surface)]"
                >
                  {name}
                </li>
              ))}
            </ul>
          </OverviewSection>
        ) : null}
      </div>
    </aside>
  );
}
