import { create } from "zustand";
import type * as Ui from "@personai/agent-ui-chat-core";

export type ActivatedSkillSource = "requested" | "loaded";

export interface SessionActivatedSkill {
  name: string;
  source: ActivatedSkillSource;
}

interface SessionActivityState {
  activatedSkills: Record<string, SessionActivatedSkill[]>;
  runtimeSignal: Record<string, number>;
  planSignal: Record<string, number>;
  artifactSignal: Record<string, number>;
  recordSkills: (sessionCode: string, skills: SessionActivatedSkill[]) => void;
  bumpRuntimeSignal: (sessionCode: string) => void;
  bumpPlanSignal: (sessionCode: string) => void;
  bumpArtifactSignal: (sessionCode: string) => void;
}

function mergeSkills(
  existing: SessionActivatedSkill[],
  incoming: SessionActivatedSkill[],
): SessionActivatedSkill[] {
  if (!incoming.length) return existing;
  const byName = new Map<string, SessionActivatedSkill>();
  for (const item of existing) {
    if (item.name.trim()) byName.set(item.name, item);
  }
  let changed = false;
  for (const item of incoming) {
    const name = item.name.trim();
    if (!name) continue;
    const prev = byName.get(name);
    if (!prev) {
      byName.set(name, { name, source: item.source });
      changed = true;
    } else if (prev.source !== "loaded" && item.source === "loaded") {
      // "loaded" is stronger evidence than "requested" when both occur.
      byName.set(name, { name, source: "loaded" });
      changed = true;
    }
  }
  return changed ? Array.from(byName.values()) : existing;
}

export const useSessionActivityStore = create<SessionActivityState>((set) => ({
  activatedSkills: {},
  runtimeSignal: {},
  planSignal: {},
  artifactSignal: {},
  recordSkills: (sessionCode, skills) => {
    if (!sessionCode || !skills.length) return;
    set((state) => {
      const current = state.activatedSkills[sessionCode] ?? [];
      const merged = mergeSkills(current, skills);
      if (merged === current) return state;
      return {
        activatedSkills: {
          ...state.activatedSkills,
          [sessionCode]: merged,
        },
      };
    });
  },
  bumpRuntimeSignal: (sessionCode) => {
    if (!sessionCode) return;
    set((state) => ({
      runtimeSignal: {
        ...state.runtimeSignal,
        [sessionCode]: (state.runtimeSignal[sessionCode] ?? 0) + 1,
      },
    }));
  },
  bumpPlanSignal: (sessionCode) => {
    if (!sessionCode) return;
    set((state) => ({
      planSignal: {
        ...state.planSignal,
        [sessionCode]: (state.planSignal[sessionCode] ?? 0) + 1,
      },
    }));
  },
  bumpArtifactSignal: (sessionCode) => {
    if (!sessionCode) return;
    set((state) => ({
      artifactSignal: {
        ...state.artifactSignal,
        [sessionCode]: (state.artifactSignal[sessionCode] ?? 0) + 1,
      },
    }));
  },
}));

const SESSION_PLAN_EVENT_NAME = "agent.session_plan";
const SESSION_ARTIFACTS_EVENT_NAME = "agent.artifacts";
const SESSION_PLAN_TOOL_NAME = "save_plan";
const SESSION_ARTIFACTS_TOOL_NAME = "artifacts_present";

const RUNTIME_TOOL_START_NAMES = new Set([
  "command_exec_stop",
  "terminal_start",
  "terminal_stop",
]);

const RUNTIME_TOOL_RESULT_NAMES = new Set([
  "command_exec",
  "command_exec_stop",
  "terminal_start",
  "terminal_stop",
]);

function parseObject(value: unknown): Record<string, unknown> | null {
  let current = value;
  if (typeof current === "string") {
    try {
      current = JSON.parse(current);
    } catch {
      return null;
    }
  }
  return current && typeof current === "object" && !Array.isArray(current)
    ? (current as Record<string, unknown>)
    : null;
}

function skillNameFromArgs(args: unknown): string | null {
  const obj = parseObject(args);
  if (!obj) return null;
  const candidate = obj.name ?? obj.skillName ?? obj.skill;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : null;
}

function batchInnerCalls(args: unknown): Array<{ toolName: string; input: unknown }> {
  const obj = parseObject(args);
  const calls = obj?.calls ?? obj?.items ?? obj?.invocations;
  if (!Array.isArray(calls)) return [];
  const results: Array<{ toolName: string; input: unknown }> = [];
  for (const item of calls) {
    const row = parseObject(item);
    if (!row) continue;
    const toolName = typeof row.tool === "string"
      ? row.tool
      : typeof row.name === "string"
        ? row.name
        : typeof row.toolName === "string"
          ? row.toolName
          : "";
    if (toolName) {
      results.push({ toolName, input: row.input ?? row.arguments ?? row });
    }
  }
  return results;
}

export function extractActivatedSkillsFromHistory(
  sessionCode: string,
  history: Ui.SessionHistory,
) {
  if (!sessionCode || !history?.records) return;
  const skills: SessionActivatedSkill[] = [];
  for (const message of history.records.messages ?? []) {
    for (const name of message.requestedSkills ?? []) {
      if (typeof name === "string" && name.trim()) {
        skills.push({ name: name.trim(), source: "requested" });
      }
    }
  }
  for (const invocation of history.records.toolInvocations ?? []) {
    if (invocation.isError) continue;
    if (invocation.toolName === "skill_load") {
      const name = skillNameFromArgs(invocation.arguments);
      if (name) skills.push({ name, source: "loaded" });
    } else if (invocation.toolName === "batch") {
      for (const inner of batchInnerCalls(invocation.arguments)) {
        if (inner.toolName === "skill_load") {
          const name = skillNameFromArgs(inner.input);
          if (name) skills.push({ name, source: "loaded" });
        }
      }
    }
  }
  if (skills.length) {
    useSessionActivityStore.getState().recordSkills(sessionCode, skills);
  }
}

export interface LiveActivityTracker {
  calls: Map<string, { name: string; args?: unknown }>;
}

export function createLiveActivityTracker(): LiveActivityTracker {
  return { calls: new Map() };
}

export function observeSessionActivityEvent(
  sessionCode: string,
  event: {
    type?: string;
    toolCallId?: string;
    toolCallName?: string;
    toolName?: string;
    toolCallArgs?: unknown;
    delta?: unknown;
    activityType?: string;
    content?: unknown;
    name?: string;
    value?: unknown;
  },
  tracker: LiveActivityTracker,
) {
  if (!sessionCode) return;
  const type = typeof event.type === "string" ? event.type.toUpperCase() : "";

  if (type === "CUSTOM") {
    if (event.name === SESSION_PLAN_EVENT_NAME) {
      useSessionActivityStore.getState().bumpPlanSignal(sessionCode);
      return;
    }
    if (event.name === SESSION_ARTIFACTS_EVENT_NAME) {
      useSessionActivityStore.getState().bumpArtifactSignal(sessionCode);
      return;
    }
  }

  const startedToolName = event.toolCallName || event.toolName;
  if (type === "TOOL_CALL_START" && event.toolCallId && startedToolName) {
    tracker.calls.set(event.toolCallId, {
      name: startedToolName,
      args: event.toolCallArgs,
    });
    if (tracker.calls.size > 512) {
      const oldest = tracker.calls.keys().next().value;
      if (oldest) tracker.calls.delete(oldest);
    }
    if (RUNTIME_TOOL_START_NAMES.has(startedToolName)) {
      useSessionActivityStore.getState().bumpRuntimeSignal(sessionCode);
    }
    return;
  }

  if (type === "TOOL_CALL_ARGS" && event.toolCallId) {
    const entry = tracker.calls.get(event.toolCallId);
    if (entry) {
      if (event.toolCallArgs !== undefined) {
        entry.args = event.toolCallArgs;
      } else if (typeof event.delta === "string") {
        const prev = typeof entry.args === "string" ? entry.args : entry.args == null ? "" : JSON.stringify(entry.args);
        const combined = `${prev}${event.delta}`;
        try {
          entry.args = JSON.parse(combined);
        } catch {
          entry.args = combined;
        }
      }
    }
    return;
  }

  if (type === "ACTIVITY_SNAPSHOT" && typeof event.activityType === "string" && event.activityType.endsWith(".tool.batch")) {
    useSessionActivityStore.getState().bumpRuntimeSignal(sessionCode);
    return;
  }

  if (type === "TOOL_CALL_RESULT") {
    const entry = event.toolCallId ? tracker.calls.get(event.toolCallId) : undefined;
    const toolName = event.toolCallName || event.toolName || entry?.name;
    const envelope = parseObject(event.content);
    const failed = envelope?.isError === true;

    if (!failed && toolName === SESSION_PLAN_TOOL_NAME) {
      useSessionActivityStore.getState().bumpPlanSignal(sessionCode);
    }
    if (!failed && toolName === SESSION_ARTIFACTS_TOOL_NAME) {
      useSessionActivityStore.getState().bumpArtifactSignal(sessionCode);
    }
    if (!event.toolCallId) return;

    if (!toolName || RUNTIME_TOOL_RESULT_NAMES.has(toolName) || toolName === "batch") {
      useSessionActivityStore.getState().bumpRuntimeSignal(sessionCode);
    }

    if (!failed && toolName === "skill_load") {
      const name = skillNameFromArgs(entry?.args);
      if (name) {
        useSessionActivityStore.getState().recordSkills(sessionCode, [{ name, source: "loaded" }]);
      }
    } else if (!failed && toolName === "batch") {
      const loaded: SessionActivatedSkill[] = [];
      for (const inner of batchInnerCalls(entry?.args)) {
        if (inner.toolName === "skill_load") {
          const name = skillNameFromArgs(inner.input);
          if (name) loaded.push({ name, source: "loaded" });
        }
      }
      if (loaded.length) {
        useSessionActivityStore.getState().recordSkills(sessionCode, loaded);
      }
    }
  }
}
