import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listPendingMcpElicitations } from "@/domain/chat/api/mcpInteractionApi";
import {
  parseMcpInteractionEvent,
  type McpElicitationInteraction,
  type McpStepUpAuthInteraction,
} from "@/domain/chat/model/mcpInteraction";
import { getServiceDataSource } from "@/shared/api/serviceConfig";

interface McpInteractionState {
  elicitations: Record<string, McpElicitationInteraction[]>;
  stepUps: Record<string, McpStepUpAuthInteraction[]>;
}

const EMPTY_STATE: McpInteractionState = { elicitations: {}, stepUps: {} };

function upsertById<T extends { id: string }>(list: T[], item: T): T[] {
  const index = list.findIndex((entry) => entry.id === item.id);
  if (index < 0) return [...list, item];
  const next = [...list];
  next[index] = item;
  return next;
}

/**
 * Captures MCP AGUI CUSTOM events from the live chat stream and restores
 * pending elicitations (which survive reconnects) through the chat API.
 * Step-up hints are live-only by backend contract; re-running the tool emits
 * them again. State is kept per session so switching tabs keeps pending cards.
 */
export function useMcpChatInteractions(sessionCode: string | null) {
  const [state, setState] = useState<McpInteractionState>(EMPTY_STATE);
  const activeSessionRef = useRef(sessionCode);
  activeSessionRef.current = sessionCode;
  // Tracks local capture timestamps per `${session}:${id}` so reconciliation
  // never wipes out a brand-new elicitation delivered over SSE mid-flight.
  const capturedAtRef = useRef(new Map<string, number>());

  const reconcile = useCallback((targetSession: string, signal?: AbortSignal) => {
    if (!targetSession || getServiceDataSource("chat") !== "api") return;
    const fetchStartedAt = Date.now();
    void listPendingMcpElicitations(targetSession, signal)
      .then((pending) => {
        if (signal?.aborted) return;
        const pendingIds = new Set(pending.map((item) => item.id));
        setState((previous) => {
          const current = previous.elicitations[targetSession] ?? [];
          let next: McpElicitationInteraction[] = [...pending];
          for (const entry of current) {
            if (pendingIds.has(entry.id)) continue;
            const capturedAt = capturedAtRef.current.get(`${targetSession}:${entry.id}`) ?? 0;
            if (capturedAt >= fetchStartedAt) {
              next = upsertById(next, entry);
            } else {
              capturedAtRef.current.delete(`${targetSession}:${entry.id}`);
            }
          }
          for (const item of pending) {
            const key = `${targetSession}:${item.id}`;
            if (!capturedAtRef.current.has(key)) {
              capturedAtRef.current.set(key, fetchStartedAt);
            }
          }
          if (
            next.length === current.length &&
            next.every((item, index) => current[index]?.id === item.id)
          ) {
            return previous;
          }
          return {
            ...previous,
            elicitations: { ...previous.elicitations, [targetSession]: next },
          };
        });
      })
      .catch(() => {
        // The pending list is a recovery aid; a live stream still shows cards.
      });
  }, []);

  useEffect(() => {
    if (!sessionCode || getServiceDataSource("chat") !== "api") return;
    const controller = new AbortController();
    reconcile(sessionCode, controller.signal);
    return () => {
      controller.abort();
    };
  }, [sessionCode, reconcile]);

  const capture = useCallback((fallbackSessionCode: string | null, event: unknown) => {
    const parsed = parseMcpInteractionEvent(event, fallbackSessionCode);
    if (!parsed) return false;
    const targetSession =
      (parsed.kind === "elicitation_resolved"
        ? parsed.sessionCode
        : parsed.request.sessionCode) ||
      fallbackSessionCode ||
      activeSessionRef.current ||
      "";
    if (!targetSession) return true;
    if (parsed.kind === "elicitation_resolved") {
      capturedAtRef.current.delete(`${targetSession}:${parsed.elicitationId}`);
      setState((previous) => {
        const current = previous.elicitations[targetSession];
        if (!current) return previous;
        const next = current.filter((entry) => entry.id !== parsed.elicitationId);
        if (next.length === current.length) return previous;
        return {
          ...previous,
          elicitations: { ...previous.elicitations, [targetSession]: next },
        };
      });
      return true;
    }
    const request = { ...parsed.request, sessionCode: targetSession };
    setState((previous) => {
      if (parsed.kind === "elicitation") {
        capturedAtRef.current.set(`${targetSession}:${request.id}`, Date.now());
        const current = previous.elicitations[targetSession] ?? [];
        return {
          ...previous,
          elicitations: {
            ...previous.elicitations,
            [targetSession]: upsertById(current, request as McpElicitationInteraction),
          },
        };
      }
      const current = previous.stepUps[targetSession] ?? [];
      return {
        ...previous,
        stepUps: {
          ...previous.stepUps,
          [targetSession]: upsertById(current, request as McpStepUpAuthInteraction),
        },
      };
    });
    return true;
  }, []);

  const removeElicitation = useCallback((session: string, id: string) => {
    capturedAtRef.current.delete(`${session}:${id}`);
    setState((previous) => {
      const current = previous.elicitations[session];
      if (!current) return previous;
      return {
        ...previous,
        elicitations: {
          ...previous.elicitations,
          [session]: current.filter((entry) => entry.id !== id),
        },
      };
    });
  }, []);

  const clearElicitationsForRun = useCallback((session: string, runCode?: string | null) => {
    setState((previous) => {
      const current = previous.elicitations[session];
      if (!current || current.length === 0) return previous;
      const next = current.filter((entry) => {
        const shouldRemove = !runCode || !entry.runCode || entry.runCode === runCode;
        if (shouldRemove) {
          capturedAtRef.current.delete(`${session}:${entry.id}`);
        }
        return !shouldRemove;
      });
      if (next.length === current.length) return previous;
      return {
        ...previous,
        elicitations: { ...previous.elicitations, [session]: next },
      };
    });
  }, []);

  const removeStepUp = useCallback((session: string, id: string) => {
    setState((previous) => {
      const current = previous.stepUps[session];
      if (!current) return previous;
      return {
        ...previous,
        stepUps: {
          ...previous.stepUps,
          [session]: current.filter((entry) => entry.id !== id),
        },
      };
    });
  }, []);

  const elicitations = useMemo(
    () => (sessionCode ? state.elicitations[sessionCode] ?? [] : []),
    [sessionCode, state.elicitations]
  );
  const stepUps = useMemo(
    () => (sessionCode ? state.stepUps[sessionCode] ?? [] : []),
    [sessionCode, state.stepUps]
  );

  // Schedule a single authoritative reconciliation right after the earliest
  // card reaches its `expiresAt` (never dropping solely on local clock drift).
  useEffect(() => {
    if (!sessionCode || elicitations.length === 0) return;
    let earliest: number | null = null;
    for (const item of elicitations) {
      if (typeof item.expiresAt === "number" && Number.isFinite(item.expiresAt)) {
        if (earliest === null || item.expiresAt < earliest) {
          earliest = item.expiresAt;
        }
      }
    }
    if (earliest === null) return;
    const controller = new AbortController();
    const delay = Math.max(0, earliest - Date.now() + 1500);
    const timer = window.setTimeout(() => {
      reconcile(sessionCode, controller.signal);
    }, delay);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [sessionCode, elicitations, reconcile]);

  return {
    elicitations,
    stepUps,
    capture,
    reconcile,
    clearElicitationsForRun,
    removeElicitation,
    removeStepUp,
  };
}
