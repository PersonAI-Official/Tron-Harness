import {
  ChevronDown,
  ChevronRight,
  Bot,
  CircleAlert,
  CircleDot,
  ClipboardList,
  Download,
  Eye,
  Files,
  FileText,
  Folder,
  GitBranch,
  LayoutPanelLeft,
  LoaderCircle,
  Pause,
  Pencil,
  Play,
  Trash2,
  Ban,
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
import { formatArtifactSize } from "@personai/agent-ui-chat-core";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { useChatEffectiveSkillsQuery } from "@/domain/chat/hooks/useChatInputSuggestions";
import { useSessionDirectoryContext } from "@/domain/chat/hooks/useSessionDirectoryContext";
import type { ChatSubagent } from "@/domain/chat/model/ChatSubagent";
import {
  chatSessionPlanStatusVariant,
  type ChatSessionArtifactItem,
  type ChatSessionPlanDetail,
} from "@/domain/chat/model/ChatSessionPlan";
import type {
  ChatSession,
  ChatSessionGoalCommand,
  ChatSessionGoalStatus,
  ChatSessionGoalView,
  SetChatSessionGoalInput,
  UpdateChatSessionGoalInput,
} from "@/domain/chat/model";
import { useA2uiResultBridge } from "@/domain/chat/a2ui/resultBridge";
import { OPEN_CHAT_A2UI_RESULT_EVENT } from "@/shared/lib/shellEvents";
import { useSessionActivityStore, type SessionActivatedSkill } from "@/domain/chat/overview/sessionActivityStore";
import type { SessionRuntimeProcessesState } from "@/domain/chat/overview/useSessionRuntimeProcesses";
import { canClearGoalStatus, canStartNewGoalFromStatus, isEditableGoalStatus } from "@/domain/chat/model/goalStatusState";
import { cn } from "@/shared/lib/utils";
import { ShinyText } from "@/shared/motion";

const EMPTY_ACTIVATED_SKILLS: SessionActivatedSkill[] = [];
const EMPTY_SESSION_ARTIFACTS: ChatSessionArtifactItem[] = [];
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

function goalVerdictLabel(value: string | null | undefined, translate: (key: string) => string) {
  const normalized = value?.trim().toUpperCase();
  if (!normalized || normalized === "UNKNOWN") return null;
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
  expanded: controlledExpanded,
  onExpandedChange,
  children,
}: {
  title: ReactNode;
  icon: ReactNode;
  badge?: ReactNode;
  defaultOpen?: boolean;
  expanded?: boolean;
  onExpandedChange?: (expanded: boolean) => void;
  children: ReactNode;
}) {
  const [internalExpanded, setInternalExpanded] = useState(defaultOpen);
  const expanded = controlledExpanded ?? internalExpanded;
  const toggleExpanded = () => {
    const next = !expanded;
    if (controlledExpanded === undefined) setInternalExpanded(next);
    onExpandedChange?.(next);
  };
  return (
    <section>
      <button
        type="button"
        className="group flex w-full min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 text-left transition hover:bg-[var(--color-hover-surface)]/70"
        aria-expanded={expanded}
        onClick={toggleExpanded}
      >
        <span className="shrink-0 text-[var(--color-on-surface-variant)]">{icon}</span>
        <span className="flex min-w-0 flex-1 items-center gap-1.5">
          <span className="truncate text-xs font-medium text-[var(--color-on-surface)]">{title}</span>
          {badge ? <span className="shrink-0">{badge}</span> : null}
        </span>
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
  goal: goalProp,
  goalBusy,
  goalStatus,
  plan = null,
  planLoading = false,
  planError = null,
  artifacts = EMPTY_SESSION_ARTIFACTS,
  artifactsLoading = false,
  artifactsError = null,
  onOpenPlanDetail,
  onPreviewArtifact,
  onSaveArtifact,
  onReloadPlan,
  onReloadArtifacts,
  runtimeProcesses,
  subagents,
  onOpenSubagent,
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
  plan?: ChatSessionPlanDetail | null;
  planLoading?: boolean;
  planError?: string | null;
  artifacts?: ChatSessionArtifactItem[];
  artifactsLoading?: boolean;
  artifactsError?: string | null;
  onOpenPlanDetail?: () => void;
  onPreviewArtifact?: (item: ChatSessionArtifactItem) => void;
  onSaveArtifact?: (item: ChatSessionArtifactItem) => void;
  onReloadPlan?: () => void;
  onReloadArtifacts?: () => void;
  runtimeProcesses: SessionRuntimeProcessesState;
  subagents: { items: ChatSubagent[]; error: boolean; refresh: () => void };
  onOpenSubagent: (runId: string) => void;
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
  const syncedGoalSourceRef = useRef<string | null>(null);
  // Cleared goals remain in history, but are no longer a current goal for the overview.
  const goal = goalProp?.goal.status === "CLEARED" ? null : goalProp;
  const goalDraftSource = useMemo(() => JSON.stringify({
    goalCode: goal?.goal.goalCode ?? "",
    objective: goal?.goal.objectiveMarkdown ?? "",
    sessionCode,
  }), [goal?.goal.goalCode, goal?.goal.objectiveMarkdown, sessionCode]);

  useEffect(() => {
    setCreatingGoal(false);
    setEditingGoal(false);
  }, [sessionCode]);

  useEffect(() => {
    if (creatingGoal || editingGoal) return;
    if (syncedGoalSourceRef.current === goalDraftSource) return;
    syncedGoalSourceRef.current = goalDraftSource;
    setGoalDraft(goal?.goal.objectiveMarkdown ?? "");
  }, [creatingGoal, editingGoal, goal, goalDraftSource]);

  // Plan: expand automatically when a plan first appears or an error needs attention.
  const [planSectionExpanded, setPlanSectionExpanded] = useState(Boolean(plan || planError));
  const planSectionSessionRef = useRef(sessionCode);
  const planSectionPlanIdRef = useRef(plan?.planId ?? "");

  useEffect(() => {
    const planId = plan?.planId ?? "";
    if (planSectionSessionRef.current !== sessionCode) {
      planSectionSessionRef.current = sessionCode;
      planSectionPlanIdRef.current = "";
      setPlanSectionExpanded(Boolean(plan || planError));
    }
    if (planId && planId !== planSectionPlanIdRef.current) {
      planSectionPlanIdRef.current = planId;
      setPlanSectionExpanded(true);
    }
  }, [plan, planError, sessionCode]);

  useEffect(() => {
    if (planError) setPlanSectionExpanded(true);
  }, [planError]);

  // Deliverables: expand by default on a session when artifacts appear or an error needs attention.
  const [artifactsSectionExpanded, setArtifactsSectionExpanded] = useState(true);
  const artifactsSectionSessionRef = useRef(sessionCode);

  useEffect(() => {
    if (artifactsSectionSessionRef.current !== sessionCode) {
      artifactsSectionSessionRef.current = sessionCode;
      setArtifactsSectionExpanded(true);
    }
  }, [sessionCode]);

  useEffect(() => {
    if (artifactsError) setArtifactsSectionExpanded(true);
  }, [artifactsError]);

  const directoryContextQuery = useSessionDirectoryContext(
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
  const canvasResultView = useA2uiResultBridge((state) => (sessionCode ? state.views[sessionCode] : undefined));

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

  const canCreateGoal = Boolean(sessionCode && onCreateGoal && (!goal || canStartNewGoalFromStatus(goal.goal.status)));
  const canEditGoal = Boolean(goal && onUpdateGoal && isEditableGoalStatus(goal.goal.status));
  const goalExecutionState = goal?.goal.executionState && goal.goal.executionState !== "IDLE"
    ? goal.goal.executionState : runActive ? "RUNNING" : "IDLE";
  const goalStatusLabel = goal ? t(goal.goal.status === "ACTIVE"
    ? `chat.shortTermMemory.executionStates.${goalExecutionState}`
    : `chat.shortTermMemory.goalStatuses.${goal.goal.status}`) : "";
  const goalVerdictText = goal ? goalVerdictLabel(goal.goal.lastVerdict, t) : null;
  const showGoalVerdict = Boolean(goalVerdictText && goalVerdictText !== goalStatusLabel);
  const goalIsRunning = Boolean(goal?.goal.status === "ACTIVE" && goalExecutionState === "RUNNING");
  const pausedReason = goal?.goal.status === "PAUSED" ? t(
    `chat.shortTermMemory.pauseReasons.${goal.goal.lastReason || "user_paused"}`,
    { defaultValue: goal.goal.lastReason ?? "" },
  ) : null;

  async function handleSaveNewGoal() {
    if (!sessionCode || !onCreateGoal) return;
    const objective = goalDraft.trim();
    if (!objective) return;
    const saved = await onCreateGoal({
      sessionCode,
      objective,
    });
    if (saved !== false) {
      setGoalDraft("");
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
    });
    if (saved !== false) setEditingGoal(false);
  }

  function startCreateGoal() {
    setGoalDraft("");
    setEditingGoal(false);
    setCreatingGoal(true);
  }

  function startEditGoal() {
    setGoalDraft(goal?.goal.objectiveMarkdown ?? "");
    setCreatingGoal(false);
    setEditingGoal(true);
  }

  if (!open) return null;

  const { commands, terminals, totalRunningCount } = runtimeProcesses;
  const sortedTerminals = terminals.filter((item) => item.running);
  const backgroundTasks = [
    ...commands.map((item) => ({ key: `command:${item.taskId}`, label: singleLineCommand(item.command), stopping: Boolean(runtimeProcesses.stoppingCommandIds[item.taskId]), stop: () => runtimeProcesses.stopCommand(item.taskId), open: () => runtimeProcesses.openCommand(item.taskId) })),
    ...sortedTerminals.map((item) => ({ key: `terminal:${item.terminalId}`, label: singleLineCommand([item.command, ...item.args].join(" ")), stopping: Boolean(runtimeProcesses.stoppingTerminalIds[item.terminalId]), stop: () => runtimeProcesses.stopTerminal(item.terminalId), open: () => runtimeProcesses.openTerminal(item.terminalId) })),
  ];

  const directories = directoryContextQuery.data.directories ?? [];
  const standaloneDirInfo = directoryContextQuery.data.workingDirectoryInfo ?? null;
  const standaloneDirPath = standaloneDirInfo?.workingDirectory ?? directoryContextQuery.data.workingDirectory ?? null;
  const hasDirectoryContext = directories.length > 0 || Boolean(standaloneDirPath);
  const showPlanSection = Boolean(plan || planError);
  const showArtifactsSection = Boolean(artifacts.length > 0 || artifactsError);
  const canvasSurface = canvasResultView?.surface;
  const showCanvasSection = Boolean(canvasSurface);
  const planStatusLabel = plan ? t(`chat.management.planArtifacts.status.${plan.status}`) : "";

  return (
    <aside
      aria-label={t("chat.overview.title")}
      data-testid="chat-session-overview-panel"
      className="absolute right-3 top-3 z-20 flex max-h-[calc(100%-1.5rem)] w-[18.5rem] max-w-[calc(100%-1.5rem)] flex-col overflow-hidden rounded-xl border border-[var(--color-outline-variant)]/70 bg-[var(--color-elevated-surface)]/95 text-[var(--color-on-surface)] shadow-lg backdrop-blur-md"
    >
      <header className="flex shrink-0 items-center justify-between gap-2 px-3 pb-1 pt-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <span className="truncate text-xs font-medium text-[var(--color-on-surface-variant)]">{t("chat.overview.title")}</span>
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
              directoryContextQuery.retry();
              goalStatus?.retry?.();
              subagents.refresh();
              void effectiveSkillsQuery.refetch();
              onReloadPlan?.();
              onReloadArtifacts?.();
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
        {goal || goalStatus?.error || creatingGoal ? <OverviewSection
          title={t("chat.shortTermMemory.goal")}
          defaultOpen
          icon={goalIsRunning
            ? <LoaderCircle className="size-3.5 animate-spin text-[var(--color-focus-ring)]" />
            : <Target className="size-3.5" />}
          badge={goal ? (
            <span className="inline-flex items-center gap-1.5">
              <Badge className="h-4 rounded px-1.5 text-[10px]" variant={goalStatusTone(goal.goal.status)}>
                {goalStatusLabel}
              </Badge>
              {goal.goal.runsUsed > 0 ? (
                <span className="text-[11px] font-normal text-[var(--color-on-surface-variant)]">
                  {t("chat.shortTermMemory.goalRunCount", { used: goal.goal.runsUsed })}
                </span>
              ) : null}
            </span>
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
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    className={smallActionBtn()}
                    disabled={goalBusy || !goalDraft.trim()}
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
              <div className="flex items-start justify-between gap-1.5">
                <p className="max-h-24 min-w-0 flex-1 overflow-y-auto whitespace-pre-wrap break-words leading-relaxed text-[var(--color-on-surface)]">
                  {goal.goal.objectiveMarkdown}
                </p>
                <div className="flex max-w-[3.25rem] shrink-0 flex-wrap items-center justify-end gap-0.5">
                  {canEditGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.editGoal")} title={t("chat.shortTermMemory.editGoal")} onClick={startEditGoal}>
                      <Pencil className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                  {goal.goal.status === "ACTIVE" && onPauseGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.pauseGoal")} title={t("chat.shortTermMemory.pauseGoal")} onClick={() => void onPauseGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                      <Pause className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                  {(goal.goal.status === "PAUSED" || goal.goal.status === "BLOCKED" || (goal.goal.status === "ACTIVE" && goalExecutionState === "IDLE" && !runActive)) && onResumeGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.resumeGoal")} title={t("chat.shortTermMemory.resumeGoal")} onClick={() => void onResumeGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                      <Play className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                  {isEditableGoalStatus(goal.goal.status) && onCancelGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.cancelGoal")} title={t("chat.shortTermMemory.cancelGoal")} onClick={() => void onCancelGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                      <Ban className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                  {canClearGoalStatus(goal.goal.status) && onClearGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.clearGoal")} title={t("chat.shortTermMemory.clearGoal")} onClick={() => void onClearGoal({ sessionCode: goal.goal.sessionCode, goalCode: goal.goal.goalCode })}>
                      <Trash2 className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                  {canCreateGoal ? (
                    <Button type="button" variant="ghost" size="icon-sm" className="size-6 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]" disabled={goalBusy} aria-label={t("chat.shortTermMemory.newGoal")} title={t("chat.shortTermMemory.newGoal")} onClick={startCreateGoal}>
                      <Plus className="size-3.5" aria-hidden="true" />
                    </Button>
                  ) : null}
                </div>
              </div>
              {showGoalVerdict ? (
                <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-[var(--color-on-surface-variant)]">
                  <span>{goalVerdictText}</span>
                </div>
              ) : null}
              {pausedReason ? (
                <p className="text-[11px] text-[var(--color-on-surface-variant)]">{pausedReason}</p>
              ) : null}
              {goal.goal.status === "PAUSED" && runActive ? (
                <p className="text-[11px] text-[var(--color-on-surface-variant)]">{t("chat.shortTermMemory.currentRunFinishing")}</p>
              ) : null}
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
            </div>
          ) : null}
        </OverviewSection> : null}

        {/* 2. 工作目录（默认展开，不展示全路径，每项右侧提供打开终端按钮） */}
        {hasDirectoryContext ? (
          <OverviewSection
            title={t("chat.overview.workspaceAndBranch")}
            defaultOpen
            icon={<Folder className="size-3.5" />}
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
                    <div key={`${dir.directoryCode ?? ""}:${dir.path}`} className="space-y-0.5">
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
        {backgroundTasks.length > 0 ? <OverviewSection
          title={t("chat.overview.backgroundTasks")}
          defaultOpen={false}
          icon={<Terminal className="size-3.5" />}
          badge={totalRunningCount > 0 ? (
            <Badge className="h-4 gap-1 rounded px-1.5 text-[10px]" variant="info">
              <span className="size-1.5 rounded-full bg-emerald-500 animate-pulse" aria-hidden="true" />
              {totalRunningCount}
            </Badge>
          ) : null}
        >
          <div className="space-y-1">
            {backgroundTasks.map((item) => (
              <div
                key={item.key}
                onClick={item.open}
                className="group flex cursor-pointer items-center gap-2 rounded-md bg-[var(--color-surface-container)]/45 px-2 py-1.5 transition hover:bg-[var(--color-hover-surface)]/70"
              >
                <span className="size-1.5 shrink-0 animate-pulse rounded-full bg-emerald-500" aria-hidden="true" />
                <button type="button" onClick={(e) => { e.stopPropagation(); item.open(); }} className="min-w-0 flex-1 truncate text-left font-mono text-[11px] text-[var(--color-on-surface)]" title={item.label}>{item.label}</button>
                <button type="button" disabled={item.stopping} onClick={(e) => { e.stopPropagation(); void item.stop(); }} className={cn("inline-flex h-6 shrink-0 items-center gap-1 rounded px-1.5 text-[10px] font-medium text-destructive transition hover:bg-destructive/10 disabled:opacity-50", !item.stopping && HOVER_REVEAL_CLASS)}>
                  <Square className="size-2.5 fill-current" aria-hidden="true" />
                  <span>{t("chat.management.backgroundCommands.stop")}</span>
                </button>
              </div>
            ))}
          </div>
        </OverviewSection> : null}

        {subagents.items.length > 0 || subagents.error ? (
          <OverviewSection
            title={t("chat.subagents.title")}
            icon={<Bot className="size-3.5" />}
            badge={subagents.items.length > 0 ? <Badge className="h-4 rounded px-1.5 text-[10px]" variant="secondary">{subagents.items.length}</Badge> : null}
          >
            {subagents.error ? <p role="alert" className="text-[11px] text-[var(--color-error)]">{t("chat.subagents.loadFailed")}</p> : null}
            <ul className="max-h-48 space-y-0.5 overflow-y-auto">
              {subagents.items.map((item) => (
                <li key={item.runId}>
                  <button type="button" className="flex w-full min-w-0 items-center gap-2 rounded-md px-1.5 py-1 text-left transition hover:bg-[var(--color-hover-surface)]/70" onClick={() => onOpenSubagent(item.runId)}>
                    <span className={cn("size-1.5 shrink-0 rounded-full", item.status === "Running" ? "animate-pulse bg-emerald-500" : item.status === "Failed" ? "bg-[var(--color-error)]" : "bg-[var(--color-outline)]")} aria-hidden="true" />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-[11px] font-medium">{item.agentName}</span>
                      <span className="block truncate text-[10px] text-[var(--color-on-surface-variant)]" title={item.task}>{item.task}</span>
                    </span>
                    <span className="shrink-0 text-[10px] text-[var(--color-on-surface-variant)]">{t(`chat.subagents.statuses.${item.status}`)}</span>
                  </button>
                </li>
              ))}
            </ul>
          </OverviewSection>
        ) : null}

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

        {/* 5. 计划（仅在存在 Plan 或错误时显示） */}
        {showPlanSection ? (
          <OverviewSection
            title={t("chat.management.planArtifacts.planTab")}
            icon={<ClipboardList className="size-3.5" />}
            badge={planLoading ? (
              <LoaderCircle
                aria-label={t("chat.management.planReview.loading")}
                className="size-3 motion-safe:animate-spin text-[var(--color-on-surface-variant)]"
              />
            ) : null}
            defaultOpen
            expanded={planSectionExpanded}
            onExpandedChange={setPlanSectionExpanded}
          >
            <div className="space-y-2">
              {planError ? (
                <div role="alert" className="flex items-start justify-between gap-2 rounded-md bg-destructive/8 px-2 py-1.5 text-[11px] text-[var(--color-error)]">
                  <span className="flex min-w-0 items-start gap-1">
                    <CircleAlert aria-hidden="true" className="mt-0.5 size-3 shrink-0" />
                    <span className="break-words">{planError}</span>
                  </span>
                  {onReloadPlan ? (
                    <button type="button" className={smallActionBtn()} onClick={onReloadPlan}>
                      {t("chat.management.planArtifacts.retry")}
                    </button>
                  ) : null}
                </div>
              ) : null}

              {plan ? (
                <button
                  type="button"
                  onClick={onOpenPlanDetail}
                  disabled={!onOpenPlanDetail}
                  className="flex w-full min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 rounded-lg border border-[var(--color-outline-variant)]/70 bg-[var(--color-surface)] px-3 py-2 text-left transition hover:bg-[var(--color-hover-surface)]/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:cursor-default"
                >
                  <span className="min-w-0 break-words text-[11px] font-medium leading-4 text-[var(--color-on-surface)]">
                    {plan.title}
                  </span>
                  <Badge variant="secondary" className="h-4 shrink-0 rounded px-1.5 text-[10px]">
                    v{plan.revision}
                  </Badge>
                  <Badge
                    variant={chatSessionPlanStatusVariant(plan.status)}
                    className="h-4 shrink-0 rounded px-1.5 text-[10px]"
                  >
                    {planStatusLabel}
                  </Badge>
                </button>
              ) : null}
            </div>
          </OverviewSection>
        ) : null}

        {/* 6. 交付产物（仅在存在产物或错误时显示） */}
        {showArtifactsSection ? (
          <OverviewSection
            title={t("chat.management.planArtifacts.artifactsTitle")}
            icon={<Files className="size-3.5" />}
            badge={artifacts.length > 0 || artifactsLoading ? (
              <span className="inline-flex items-center gap-1">
                {artifacts.length > 0 ? (
                  <Badge variant="secondary" className="h-4 rounded px-1.5 text-[10px]">
                    {artifacts.length}
                  </Badge>
                ) : null}
                {artifactsLoading ? (
                  <LoaderCircle
                    aria-label={t("chat.management.planArtifacts.loading")}
                    className="size-3 motion-safe:animate-spin text-[var(--color-on-surface-variant)]"
                  />
                ) : null}
              </span>
            ) : null}
            defaultOpen
            expanded={artifactsSectionExpanded}
            onExpandedChange={setArtifactsSectionExpanded}
          >
            <div className="space-y-1">
              {artifactsError ? (
                <div role="alert" className="flex items-start justify-between gap-2 rounded-md bg-destructive/8 px-2 py-1.5 text-[11px] text-[var(--color-error)]">
                  <span className="flex min-w-0 items-start gap-1">
                    <CircleAlert aria-hidden="true" className="mt-0.5 size-3 shrink-0" />
                    <span className="break-words">{artifactsError}</span>
                  </span>
                  {onReloadArtifacts ? (
                    <button type="button" className={smallActionBtn()} onClick={onReloadArtifacts}>
                      {t("chat.management.planArtifacts.retry")}
                    </button>
                  ) : null}
                </div>
              ) : null}
              {artifacts.length > 0 ? (
                <ul className="space-y-0.5">
                  {artifacts.map((item) => {
                    const size = typeof item.byteSize === "number" ? formatArtifactSize(item.byteSize) : "";
                    const previewLabel = t("chat.management.planArtifacts.previewLabel", { name: item.display });
                    return (
                      <li key={`${item.runCode}:${item.id}`}>
                        <ContextMenu>
                          <ContextMenuTrigger
                            render={(
                              <button
                                type="button"
                                aria-label={previewLabel}
                                title={previewLabel}
                                disabled={!onPreviewArtifact}
                                onClick={() => onPreviewArtifact?.(item)}
                                className="flex w-full min-w-0 items-start gap-2 rounded-md px-1.5 py-1 text-left transition hover:bg-[var(--color-hover-surface)]/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:cursor-default disabled:opacity-70"
                              >
                                <FileText aria-hidden="true" className="mt-0.5 size-3.5 shrink-0 text-[var(--color-on-surface-variant)]" />
                                <span className="min-w-0 flex-1">
                                  <span className="block truncate text-[11px] font-medium text-[var(--color-on-surface)]">
                                    {item.display}
                                  </span>
                                  {size ? (
                                    <span className="mt-0.5 block truncate text-[10px] text-[var(--color-on-surface)]">
                                      {size}
                                    </span>
                                  ) : null}
                                </span>
                              </button>
                            )}
                          />
                          <ContextMenuContent>
                            <ContextMenuItem
                              className="gap-1.5"
                              disabled={!onPreviewArtifact}
                              onClick={() => onPreviewArtifact?.(item)}
                            >
                              <Eye aria-hidden="true" className="size-4" />
                              {t("chat.artifactPreview.preview")}
                            </ContextMenuItem>
                            <ContextMenuItem
                              className="gap-1.5"
                              disabled={!onSaveArtifact}
                              onClick={() => onSaveArtifact?.(item)}
                            >
                              <Download aria-hidden="true" className="size-4" />
                              {t("chat.artifactPreview.save")}
                            </ContextMenuItem>
                          </ContextMenuContent>
                        </ContextMenu>
                      </li>
                    );
                  })}
                </ul>
              ) : null}
            </div>
          </OverviewSection>
        ) : null}
        {/* 7. 动态展示（仅在会话存在 A2UI result 卡片时显示） */}
        {showCanvasSection && canvasSurface ? (
          <OverviewSection
            title={t("chat.overview.canvas")}
            icon={<LayoutPanelLeft className="size-3.5" />}
            defaultOpen
          >
            <button
              type="button"
              onClick={() => {
                window.dispatchEvent(new CustomEvent(OPEN_CHAT_A2UI_RESULT_EVENT, { detail: sessionCode }));
              }}
              className="flex w-full min-w-0 items-center justify-between gap-2 rounded-lg border border-[var(--color-outline-variant)]/70 bg-[var(--color-surface)] px-3 py-2 text-left transition hover:bg-[var(--color-hover-surface)]/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)]"
            >
              <span className="min-w-0 flex-1 truncate text-[11px] font-medium leading-4 text-[var(--color-on-surface)]">
                {canvasResultView?.title || t("chat.a2uiResult.tab")}
              </span>
              <Badge variant="secondary" className="h-4 shrink-0 rounded px-1.5 text-[10px]">
                {t(canvasSurface.mode === "Reusable" ? "chat.a2uiResult.modeInteractive" : "chat.a2uiResult.modeDisplay")}
              </Badge>
            </button>
          </OverviewSection>
        ) : null}
      </div>
    </aside>
  );
}
