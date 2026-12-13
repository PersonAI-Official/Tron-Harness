import { useCallback, useEffect, useState } from "react";
import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import {
  backgroundCommandsEndpoint,
  filterBackgroundCommands,
  type BackgroundCommandItem,
} from "@/domain/chat/components/ChatBackgroundCommandsControl";
import {
  openAgentTerminal,
  refreshAgentTerminals,
  stopAgentTerminal,
  useAgentTerminals,
  type AgentTerminalInfo,
} from "@/domain/chat/terminal/store";
import { useSessionActivityStore } from "./sessionActivityStore";

const EMPTY_TERMINALS: AgentTerminalInfo[] = [];

function sameCommands(a: BackgroundCommandItem[], b: BackgroundCommandItem[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const left = a[i];
    const right = b[i];
    if (
      left.taskId !== right.taskId ||
      left.command !== right.command ||
      left.cwd !== right.cwd ||
      left.pid !== right.pid ||
      left.tty !== right.tty
    ) {
      return false;
    }
  }
  return true;
}

export interface SessionRuntimeProcessesState {
  commands: BackgroundCommandItem[];
  terminals: AgentTerminalInfo[];
  runningCommandCount: number;
  runningTerminalCount: number;
  totalRunningCount: number;
  loading: boolean;
  stoppingCommandIds: Record<string, boolean>;
  stoppingTerminalIds: Record<string, boolean>;
  refresh: () => Promise<void>;
  stopCommand: (taskId: string) => Promise<void>;
  stopTerminal: (terminalId: string) => Promise<void>;
  openTerminal: (terminalId: string) => void;
  openCommand: (taskId: string) => void;
}

export function useSessionRuntimeProcesses({
  sessionCode,
  runActive,
  panelOpen,
  onError,
}: {
  sessionCode?: string | null;
  runActive: boolean;
  panelOpen: boolean;
  onError?: (message: string) => void;
}): SessionRuntimeProcessesState {
  const apiEnabled = getServiceDataSource("chat") === "api";
  const [commands, setCommands] = useState<BackgroundCommandItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [stoppingCommandIds, setStoppingCommandIds] = useState<Record<string, boolean>>({});
  const [stoppingTerminalIds, setStoppingTerminalIds] = useState<Record<string, boolean>>({});
  const terminals = useAgentTerminals((state) => (sessionCode ? state.sessions[sessionCode]?.terminals : undefined) ?? EMPTY_TERMINALS);
  const runtimeSignal = useSessionActivityStore((state) => (sessionCode ? state.runtimeSignal[sessionCode] ?? 0 : 0));

  const fetchAll = useCallback(async (signal?: AbortSignal) => {
    if (!sessionCode || !apiEnabled) {
      setCommands([]);
      return;
    }
    const [cmdResult] = await Promise.allSettled([
      requestApi<BackgroundCommandItem[]>(backgroundCommandsEndpoint(sessionCode), { signal }),
      refreshAgentTerminals(sessionCode, signal),
    ]);
    if (signal?.aborted) return;
    if (cmdResult.status === "fulfilled") {
      const backgroundCommands = filterBackgroundCommands(cmdResult.value);
      setCommands((current) => (sameCommands(current, backgroundCommands) ? current : backgroundCommands));
    }
  }, [apiEnabled, sessionCode]);

  const refresh = useCallback(async () => {
    if (!sessionCode || !apiEnabled) return;
    setLoading(true);
    try {
      await fetchAll();
    } finally {
      setLoading(false);
    }
  }, [apiEnabled, fetchAll, sessionCode]);

  const runningCommandCount = commands.length;
  const runningTerminalCount = terminals.filter((item) => item.running).length;
  const totalRunningCount = runningCommandCount + runningTerminalCount;

  useEffect(() => {
    if (!sessionCode || !apiEnabled) {
      setCommands([]);
      return;
    }
    let cancelled = false;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;

    const poll = async () => {
      try {
        await fetchAll(controller.signal);
        if (!cancelled && (runActive || panelOpen || totalRunningCount > 0)) {
          timer = setTimeout(() => {
            void poll();
          }, 2000);
        }
      } catch {
        if (!cancelled && (runActive || panelOpen || totalRunningCount > 0)) {
          timer = setTimeout(() => {
            void poll();
          }, 3000);
        }
      }
    };

    void poll();
    return () => {
      cancelled = true;
      controller.abort();
      if (timer) clearTimeout(timer);
    };
  }, [apiEnabled, fetchAll, panelOpen, runActive, runtimeSignal, sessionCode, totalRunningCount]);

  const stopCommand = useCallback(async (taskId: string) => {
    if (!sessionCode || stoppingCommandIds[taskId]) return;
    setStoppingCommandIds((current) => ({ ...current, [taskId]: true }));
    try {
      await requestApi(`POST ${backgroundCommandsEndpoint(sessionCode, taskId)}`);
      await fetchAll();
    } catch (reason) {
      onError?.(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setStoppingCommandIds((current) => {
        const next = { ...current };
        delete next[taskId];
        return next;
      });
    }
  }, [fetchAll, onError, sessionCode, stoppingCommandIds]);

  const stopTerminal = useCallback(async (terminalId: string) => {
    if (!sessionCode || stoppingTerminalIds[terminalId]) return;
    setStoppingTerminalIds((current) => ({ ...current, [terminalId]: true }));
    try {
      await stopAgentTerminal(sessionCode, terminalId);
    } catch (reason) {
      onError?.(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setStoppingTerminalIds((current) => {
        const next = { ...current };
        delete next[terminalId];
        return next;
      });
    }
  }, [onError, sessionCode, stoppingTerminalIds]);

  const openTerminal = useCallback((terminalId: string) => {
    if (!sessionCode) return;
    openAgentTerminal(sessionCode, terminalId, { revealPanel: false });
    window.dispatchEvent(new CustomEvent("tron:open-background-command", { detail: { sessionCode, taskId: terminalId, source: "terminal" } }));
  }, [sessionCode]);

  const openCommand = useCallback((taskId: string) => {
    window.dispatchEvent(new CustomEvent("tron:open-background-command", { detail: { sessionCode, taskId } }));
  }, [sessionCode]);

  return {
    commands,
    terminals,
    runningCommandCount,
    runningTerminalCount,
    totalRunningCount,
    loading,
    stoppingCommandIds,
    stoppingTerminalIds,
    refresh,
    stopCommand,
    stopTerminal,
    openTerminal,
    openCommand,
  };
}
