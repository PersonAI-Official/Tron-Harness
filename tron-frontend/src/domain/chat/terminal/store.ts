import { create } from "zustand";
import { requestApi } from "@/shared/api/httpClient";
export interface AgentTerminalInfo {
  terminalId: string;
  command: string;
  args: string[];
  cwd: string;
  running: boolean;
  exitCode: number | null;
}
export interface TerminalOutput {
  terminalId: string;
  cwd: string;
  running: boolean;
  exitCode: number | null;
  output: string;
  nextCursor: number;
  truncated: boolean;
  outputClosed: boolean;
}
interface Log {
  text: string;
  cursor: number;
  truncated: boolean;
  closed: boolean;
}
interface Session {
  tabs: string[];
  dismissedTabs: string[];
  selected: string;
  selectionSeq: number;
  terminals: AgentTerminalInfo[];
  logs: Record<string, Log>;
  error: string;
}
const empty = (): Session => ({
  tabs: [],
  dismissedTabs: [],
  selected: "",
  selectionSeq: 0,
  terminals: [],
  logs: {},
  error: "",
});
const savedTabs = (code: string): Pick<Session, "tabs" | "selected"> => {
  try {
    const value = JSON.parse(
      sessionStorage.getItem(`tron.agent-terminals.${code}`) || "null",
    );
    if (
      value &&
      Array.isArray(value.tabs) &&
      value.tabs.every((id: unknown) => typeof id === "string") &&
      typeof value.selected === "string"
    )
      return {
        tabs: [...new Set<string>(value.tabs)],
        selected: value.tabs.includes(value.selected)
          ? value.selected
          : (value.tabs[0] ?? ""),
      };
  } catch {
    /* unavailable storage */
  }
  return { tabs: [], selected: "" };
};
const persist = (code: string, value: Session) => {
  try {
    sessionStorage.setItem(
      `tron.agent-terminals.${code}`,
      JSON.stringify({ tabs: value.tabs, selected: value.selected }),
    );
  } catch {
    /* optional cache */
  }
};
export const useAgentTerminals = create<{
  sessions: Record<string, Session>;
  update: (code: string, fn: (value: Session) => Session) => void;
}>((set) => ({
  sessions: {},
  update: (code, fn) =>
    set((state) => {
      const next = fn(
        state.sessions[code] ?? { ...empty(), ...savedTabs(code) },
      );
      persist(code, next);
      return { sessions: { ...state.sessions, [code]: next } };
    }),
}));
export const terminalEndpoint = (session: string, id?: string) =>
  `/api/v1/chats/sessions/${encodeURIComponent(session)}/terminals${id ? `/${encodeURIComponent(id)}` : ""}`;
export function openAgentTerminal(
  session: string,
  id: string,
  options?: { revealPanel?: boolean },
) {
  const revealPanel = options?.revealPanel !== false;
  useAgentTerminals.getState().update(session, (value) => ({
    ...value,
    tabs: value.tabs.includes(id) ? value.tabs : [...value.tabs, id],
    dismissedTabs: value.dismissedTabs.filter((item) => item !== id),
    selected: revealPanel ? id : value.selected || id,
    selectionSeq: revealPanel ? value.selectionSeq + 1 : value.selectionSeq,
  }));
  if (revealPanel) {
    window.dispatchEvent(
      new CustomEvent("tron:open-agent-terminal", {
        detail: { sessionCode: session },
      }),
    );
  }
}

export function syncRunningAgentTerminals(session: string) {
  useAgentTerminals.getState().update(session, (value) => {
    const dismissed = new Set(value.dismissedTabs);
    const additions = value.terminals
      .filter((item) => item.running && !value.tabs.includes(item.terminalId) && !dismissed.has(item.terminalId))
      .map((item) => item.terminalId);
    if (!additions.length) return value;
    const tabs = [...value.tabs, ...additions];
    return {
      ...value,
      tabs,
      selected: value.selected || tabs[0] || "",
    };
  });
}

export interface LiveTerminalEventTracker {
  toolNamesByCallId: Map<string, string>;
  seenCalls: Set<string>;
}

export function createLiveTerminalEventTracker(): LiveTerminalEventTracker {
  return {
    toolNamesByCallId: new Map(),
    seenCalls: new Set(),
  };
}

function rememberBounded<K, V>(map: Map<K, V>, key: K, value: V, limit = 512) {
  map.set(key, value);
  if (map.size > limit) {
    const oldest = map.keys().next().value;
    if (oldest !== undefined) map.delete(oldest);
  }
}

function rememberSeen(set: Set<string>, key: string, limit = 512): boolean {
  if (set.has(key)) return false;
  set.add(key);
  if (set.size > limit) {
    const oldest = set.values().next().value;
    if (oldest !== undefined) set.delete(oldest);
  }
  return true;
}

function parseJsonObject(value: unknown): Record<string, unknown> | null {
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

function extractTerminalStartIds(rawContent: unknown, expectedToolName?: string): string[] {
  const envelope = parseJsonObject(rawContent);
  if (!envelope) return [];

  if (envelope.isError === true) return [];

  const candidates: Array<{ payload: Record<string, unknown>; dedupeSuffix?: string }> = [];
  const structured = parseJsonObject(envelope.structured);

  if (structured?.kind === "toolBatch" && Array.isArray(structured.results)) {
    for (const item of structured.results) {
      const row = parseJsonObject(item);
      if (!row || row.isError === true || row.status === "Failed") continue;
      const rowStructured = parseJsonObject(row.structured) ?? parseJsonObject(row.result);
      if (rowStructured) {
        candidates.push({ payload: rowStructured });
      } else if (Array.isArray(row.content)) {
        for (const block of row.content) {
          const parsedBlock = parseJsonObject(block);
          const textPayload = parsedBlock && typeof parsedBlock.text === "string"
            ? parseJsonObject(parsedBlock.text)
            : null;
          if (textPayload) candidates.push({ payload: textPayload });
        }
      }
    }
  } else {
    if (structured) {
      candidates.push({ payload: structured });
    }
    if (!structured && Array.isArray(envelope.content)) {
      for (const block of envelope.content) {
        const parsedBlock = parseJsonObject(block);
        const textPayload = parsedBlock && typeof parsedBlock.text === "string"
          ? parseJsonObject(parsedBlock.text)
          : null;
        if (textPayload) candidates.push({ payload: textPayload });
      }
    }
    if (!structured && typeof envelope.terminalId === "string") {
      candidates.push({ payload: envelope });
    }
  }

  const ids: string[] = [];
  for (const { payload } of candidates) {
    const terminalId = payload.terminalId;
    if (typeof terminalId !== "string" || !terminalId) continue;
    // When the tool name is terminal_start, any non-error terminalId starts a terminal.
    // For batch/unnamed events, require terminal_start snapshot shape (running + command, not stopped/written).
    const looksLikeStart =
      typeof payload.command === "string" &&
      typeof payload.running === "boolean" &&
      payload.stopped !== true &&
      payload.written !== true;
    if (expectedToolName === "terminal_start" || looksLikeStart) {
      ids.push(terminalId);
    }
  }
  return ids;
}

export function observeAgentTerminalEvent(
  session: string,
  event: {
    type?: string;
    toolCallName?: string;
    toolCallId?: string;
    runId?: string;
    content?: unknown;
    activityType?: string;
  },
  tracker: LiveTerminalEventTracker,
  options?: { revealPanel?: boolean },
): boolean {
  const type = typeof event.type === "string" ? event.type.toUpperCase() : "";
  if (type === "TOOL_CALL_START" && event.toolCallId && event.toolCallName) {
    rememberBounded(tracker.toolNamesByCallId, event.toolCallId, event.toolCallName);
    return false;
  }

  if (type === "ACTIVITY_SNAPSHOT" && typeof event.activityType === "string" && event.activityType.endsWith(".tool.batch")) {
    const snapshot = parseJsonObject(event.content);
    const output = snapshot ? parseJsonObject(snapshot.output) : null;
    const ids = output ? extractTerminalStartIds(output) : [];
    let opened = false;
    for (const terminalId of ids) {
      const key = `${event.runId ?? ""}:batch:${terminalId}`;
      if (!rememberSeen(tracker.seenCalls, key)) continue;
      openAgentTerminal(session, terminalId, { revealPanel: options?.revealPanel ?? false });
      opened = true;
    }
    if (opened) void refreshAgentTerminals(session).catch(() => {});
    return opened;
  }

  if (type !== "TOOL_CALL_RESULT" || !event.toolCallId) {
    return false;
  }

  const toolName = event.toolCallName || tracker.toolNamesByCallId.get(event.toolCallId);
  if (toolName === "terminal_stop") {
    void refreshAgentTerminals(session).catch(() => {});
    return false;
  }

  if (toolName && toolName !== "terminal_start" && toolName !== "batch") {
    return false;
  }

  const ids = extractTerminalStartIds(event.content, toolName);
  if (!ids.length) return false;

  let opened = false;
  for (const terminalId of ids) {
    const callKey = `${event.runId ?? ""}:${event.toolCallId}:${terminalId}`;
    if (!rememberSeen(tracker.seenCalls, callKey)) continue;
    openAgentTerminal(session, terminalId, { revealPanel: options?.revealPanel ?? false });
    opened = true;
  }
  if (opened) {
    void refreshAgentTerminals(session).catch(() => {});
  }
  return opened;
}

export function openAgentTerminalFromLiveResult(
  session: string,
  event: {
    type?: string;
    toolCallName?: string;
    toolCallId?: string;
    runId?: string;
    content?: unknown;
  },
  seenCalls: Set<string>,
) {
  return observeAgentTerminalEvent(
    session,
    event,
    { toolNamesByCallId: new Map(), seenCalls },
    { revealPanel: false },
  );
}

export function closeAgentTerminal(session: string, id: string) {
  useAgentTerminals.getState().update(session, (value) => {
    const tabs = value.tabs.filter((key) => key !== id);
    const dismissedTabs = value.dismissedTabs.includes(id)
      ? value.dismissedTabs
      : [...value.dismissedTabs, id];
    return {
      ...value,
      tabs,
      dismissedTabs,
      selected: value.selected === id ? (tabs[0] ?? "") : value.selected,
    };
  });
}
function sameTerminals(a: AgentTerminalInfo[], b: AgentTerminalInfo[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const left = a[i];
    const right = b[i];
    if (
      left.terminalId !== right.terminalId ||
      left.running !== right.running ||
      left.exitCode !== right.exitCode ||
      left.command !== right.command ||
      left.cwd !== right.cwd ||
      left.args.length !== right.args.length ||
      left.args.some((arg, idx) => arg !== right.args[idx])
    ) {
      return false;
    }
  }
  return true;
}

export async function refreshAgentTerminals(
  session: string,
  signal?: AbortSignal,
) {
  const terminals = await requestApi<AgentTerminalInfo[]>(
    terminalEndpoint(session),
    { signal },
  );
  useAgentTerminals.getState().update(session, (value) => {
    if (value.error === "" && sameTerminals(value.terminals, terminals)) {
      return value;
    }
    return { ...value, terminals, error: "" };
  });
  return terminals;
}
export async function stopAgentTerminal(session: string, id: string) {
  await requestApi(`POST ${terminalEndpoint(session, id)}/stop`);
  await refreshAgentTerminals(session);
}
export function appendTerminalOutput(
  session: string,
  id: string,
  result: TerminalOutput,
) {
  useAgentTerminals.getState().update(session, (value) => {
    const previous = value.logs[id];
    return {
      ...value,
      logs: {
        ...value.logs,
        [id]: {
          text: ((previous?.text ?? "") + result.output).slice(-262144),
          cursor: result.nextCursor,
          truncated: Boolean(
            previous?.truncated ||
            result.truncated ||
            (previous?.text.length ?? 0) + result.output.length > 262144,
          ),
          closed: result.outputClosed,
        },
      },
      terminals: value.terminals.map((item) =>
        item.terminalId === id
          ? { ...item, running: result.running, exitCode: result.exitCode }
          : item,
      ),
    };
  });
}
