import { create } from "zustand";
import type { ChatSession } from "@/domain/chat/model";

const STORAGE_KEY = "tron.session-read-state.v1";
const MAX_STORED_SESSIONS = 1000;

interface PersistedReadState {
  seenRunBySession: Record<string, string>;
  initializedWorkspaces: Record<string, true>;
}

interface SessionReadState extends PersistedReadState {
  /** Seed existing completed sessions once per workspace so history does not appear unread on first load. */
  seedWorkspaceBaseline: (workspaceCode: string, sessions: readonly ChatSession[]) => void;
  /** Mark a session read immediately (e.g. on user click or while actively viewing). */
  markSessionRead: (sessionCode: string, runKey: string) => void;
  /** Remove stale state when sessions are deleted or archived. */
  forgetSessions: (sessionCodes: readonly string[]) => void;
}

export function getCompletedSessionRunKey(
  lastRunStatus: string | null | undefined,
  lastRunCode: string | null | undefined,
  updatedAt: string | null | undefined,
): string | null {
  if (lastRunStatus !== "COMPLETED") return null;
  if (lastRunCode && lastRunCode.trim()) return `run:${lastRunCode}`;
  if (updatedAt && updatedAt.trim()) return `ts:${updatedAt}`;
  return null;
}

function loadPersisted(): PersistedReadState {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return { seenRunBySession: {}, initializedWorkspaces: {} };
    const parsed = JSON.parse(raw) as Partial<PersistedReadState> | null;
    const seenRunBySession: Record<string, string> = {};
    if (parsed?.seenRunBySession && typeof parsed.seenRunBySession === "object") {
      for (const [k, v] of Object.entries(parsed.seenRunBySession)) {
        if (typeof v === "string" && v) seenRunBySession[k] = v;
      }
    }
    const initializedWorkspaces: Record<string, true> = {};
    if (parsed?.initializedWorkspaces && typeof parsed.initializedWorkspaces === "object") {
      for (const [k, v] of Object.entries(parsed.initializedWorkspaces)) {
        if (v === true) initializedWorkspaces[k] = true;
      }
    }
    return { seenRunBySession, initializedWorkspaces };
  } catch {
    return { seenRunBySession: {}, initializedWorkspaces: {} };
  }
}

function pruneSeenMap(map: Record<string, string>): Record<string, string> {
  const entries = Object.entries(map);
  if (entries.length <= MAX_STORED_SESSIONS) return map;
  return Object.fromEntries(entries.slice(entries.length - MAX_STORED_SESSIONS));
}

function persist(state: PersistedReadState) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({
      seenRunBySession: pruneSeenMap(state.seenRunBySession),
      initializedWorkspaces: state.initializedWorkspaces,
    }));
  } catch {
    // Ignore storage quota or private-mode failures.
  }
}

const initial = typeof window !== "undefined" ? loadPersisted() : { seenRunBySession: {}, initializedWorkspaces: {} };

export const useSessionReadStore = create<SessionReadState>((set, get) => ({
  seenRunBySession: initial.seenRunBySession,
  initializedWorkspaces: initial.initializedWorkspaces,

  seedWorkspaceBaseline(workspaceCode, sessions) {
    if (!workspaceCode) return;
    const state = get();
    if (state.initializedWorkspaces[workspaceCode]) return;
    const nextSeen = { ...state.seenRunBySession };
    for (const session of sessions) {
      const key = getCompletedSessionRunKey(session.lastRunStatus, session.lastRunCode, session.updatedAt);
      if (key && !(session.sessionCode in nextSeen)) {
        nextSeen[session.sessionCode] = key;
      }
    }
    const next: PersistedReadState = {
      seenRunBySession: pruneSeenMap(nextSeen),
      initializedWorkspaces: { ...state.initializedWorkspaces, [workspaceCode]: true },
    };
    set(next);
    persist(next);
  },

  markSessionRead(sessionCode, runKey) {
    if (!sessionCode || !runKey) return;
    const state = get();
    if (state.seenRunBySession[sessionCode] === runKey) return;
    // Refresh insertion order so recently viewed sessions survive pruning.
    const nextSeen = { ...state.seenRunBySession };
    delete nextSeen[sessionCode];
    nextSeen[sessionCode] = runKey;
    const next: PersistedReadState = {
      seenRunBySession: pruneSeenMap(nextSeen),
      initializedWorkspaces: state.initializedWorkspaces,
    };
    set(next);
    persist(next);
  },

  forgetSessions(sessionCodes) {
    if (!sessionCodes.length) return;
    const state = get();
    let changed = false;
    const nextSeen = { ...state.seenRunBySession };
    for (const code of sessionCodes) {
      if (code in nextSeen) {
        delete nextSeen[code];
        changed = true;
      }
    }
    if (!changed) return;
    const next: PersistedReadState = {
      seenRunBySession: nextSeen,
      initializedWorkspaces: state.initializedWorkspaces,
    };
    set(next);
    persist(next);
  },
}));
