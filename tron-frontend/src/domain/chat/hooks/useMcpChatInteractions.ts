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

  useEffect(() => {
    if (!sessionCode || getServiceDataSource("chat") !== "api") return;
    const controller = new AbortController();
    let active = true;
    void listPendingMcpElicitations(sessionCode, controller.signal)
      .then((pending) => {
        if (!active || pending.length === 0) return;
        setState((previous) => {
          let elicitations = previous.elicitations[sessionCode] ?? [];
          for (const request of pending) {
            elicitations = upsertById(elicitations, request);
          }
          return {
            ...previous,
            elicitations: { ...previous.elicitations, [sessionCode]: elicitations },
          };
        });
      })
      .catch(() => {
        // The pending list is a recovery aid; a live stream still shows cards.
      });
    return () => {
      active = false;
      controller.abort();
    };
  }, [sessionCode]);

  const capture = useCallback((fallbackSessionCode: string | null, event: unknown) => {
    const parsed = parseMcpInteractionEvent(event, fallbackSessionCode);
    if (!parsed) return false;
    const targetSession =
      parsed.request.sessionCode || fallbackSessionCode || activeSessionRef.current || "";
    if (!targetSession) return true;
    const request = { ...parsed.request, sessionCode: targetSession };
    setState((previous) => {
      if (parsed.kind === "elicitation") {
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

  return {
    elicitations,
    stepUps,
    capture,
    removeElicitation,
    removeStepUp,
  };
}
