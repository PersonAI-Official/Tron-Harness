import { useCallback, useEffect, useRef, useState, type SetStateAction } from "react";
import { useTranslation } from "react-i18next";

import { getSessionPlan, listSessionArtifacts } from "../api/chatPlanApi";
import type { ChatSessionArtifactItem, ChatSessionPlanDetail } from "../model/ChatSessionPlan";
import { useSessionActivityStore } from "../overview/sessionActivityStore";

const EMPTY_ARTIFACTS: ChatSessionArtifactItem[] = [];

interface PlanLoadState {
  sessionCode: string;
  plan: ChatSessionPlanDetail | null;
  loading: boolean;
  error: string | null;
}

interface ArtifactsLoadState {
  sessionCode: string;
  items: ChatSessionArtifactItem[];
  loading: boolean;
  error: string | null;
}

const EMPTY_PLAN_STATE: PlanLoadState = {
  sessionCode: "",
  plan: null,
  loading: false,
  error: null,
};

const EMPTY_ARTIFACTS_STATE: ArtifactsLoadState = {
  sessionCode: "",
  items: EMPTY_ARTIFACTS,
  loading: false,
  error: null,
};

function errorText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim()) return error.message;
  if (typeof error === "string" && error.trim()) return error;
  return fallback;
}

function isAbortError(error: unknown): boolean {
  return error instanceof DOMException
    ? error.name === "AbortError"
    : error instanceof Error && error.name === "AbortError";
}

/**
 * Reads the persisted plan and delivered artifacts of the active session.
 * Signals emitted by `save_plan` / artifact tools silently refresh the data.
 * The hook never opens or focuses the overview panel.
 */
export function useSessionPlan(sessionCode: string, refreshKey = 0) {
  const { t } = useTranslation("pages");
  const tRef = useRef(t);
  tRef.current = t;

  const planSignal = useSessionActivityStore((state) => (
    sessionCode ? state.planSignal[sessionCode] ?? 0 : 0
  ));
  const artifactSignal = useSessionActivityStore((state) => (
    sessionCode ? state.artifactSignal[sessionCode] ?? 0 : 0
  ));

  const [planState, setPlanState] = useState<PlanLoadState>(EMPTY_PLAN_STATE);
  const [artifactsState, setArtifactsState] = useState<ArtifactsLoadState>(EMPTY_ARTIFACTS_STATE);
  const [planReloadKey, setPlanReloadKey] = useState(0);
  const [artifactsReloadKey, setArtifactsReloadKey] = useState(0);

  const sessionCodeRef = useRef(sessionCode);
  sessionCodeRef.current = sessionCode;
  const planRequestRef = useRef(0);
  const artifactsRequestRef = useRef(0);

  useEffect(() => {
    const code = sessionCode;
    if (!code) {
      planRequestRef.current += 1;
      setPlanState((current) => (current === EMPTY_PLAN_STATE ? current : EMPTY_PLAN_STATE));
      return;
    }
    const controller = new AbortController();
    const requestId = ++planRequestRef.current;
    setPlanState((current) => (
      current.sessionCode === code
        ? { ...current, loading: true, error: null }
        : { sessionCode: code, plan: null, loading: true, error: null }
    ));
    void getSessionPlan(code, controller.signal).then((plan) => {
      if (controller.signal.aborted || requestId !== planRequestRef.current || sessionCodeRef.current !== code) return;
      setPlanState({ sessionCode: code, plan, loading: false, error: null });
    }).catch((error: unknown) => {
      if (controller.signal.aborted || requestId !== planRequestRef.current || sessionCodeRef.current !== code) return;
      if (isAbortError(error)) return;
      setPlanState((current) => (
        current.sessionCode === code
          ? { ...current, loading: false, error: errorText(error, tRef.current("chat.management.planReview.loadFailed")) }
          : current
      ));
    });
    return () => {
      controller.abort();
    };
  }, [planReloadKey, planSignal, refreshKey, sessionCode]);

  useEffect(() => {
    const code = sessionCode;
    if (!code) {
      artifactsRequestRef.current += 1;
      setArtifactsState((current) => (
        current === EMPTY_ARTIFACTS_STATE ? current : EMPTY_ARTIFACTS_STATE
      ));
      return;
    }
    const controller = new AbortController();
    const requestId = ++artifactsRequestRef.current;
    setArtifactsState((current) => (
      current.sessionCode === code
        ? { ...current, loading: true, error: null }
        : { sessionCode: code, items: EMPTY_ARTIFACTS, loading: true, error: null }
    ));
    void listSessionArtifacts(code, controller.signal).then((items) => {
      if (controller.signal.aborted || requestId !== artifactsRequestRef.current || sessionCodeRef.current !== code) return;
      setArtifactsState({ sessionCode: code, items, loading: false, error: null });
    }).catch((error: unknown) => {
      if (controller.signal.aborted || requestId !== artifactsRequestRef.current || sessionCodeRef.current !== code) return;
      if (isAbortError(error)) return;
      setArtifactsState((current) => (
        current.sessionCode === code
          ? { ...current, loading: false, error: errorText(error, tRef.current("chat.management.planArtifacts.loadFailed")) }
          : current
      ));
    });
    return () => {
      controller.abort();
    };
  }, [artifactSignal, artifactsReloadKey, refreshKey, sessionCode]);

  const planStateMatches = planState.sessionCode === sessionCode;
  const plan = planStateMatches ? planState.plan : null;
  const planLoading = Boolean(sessionCode) && (!planStateMatches || planState.loading);
  const planError = planStateMatches ? planState.error : null;

  const artifactsStateMatches = artifactsState.sessionCode === sessionCode;
  const artifacts = artifactsStateMatches ? artifactsState.items : EMPTY_ARTIFACTS;
  const artifactsLoading = Boolean(sessionCode) && (!artifactsStateMatches || artifactsState.loading);
  const artifactsError = artifactsStateMatches ? artifactsState.error : null;

  const reloadPlan = useCallback(() => setPlanReloadKey((current) => current + 1), []);
  const reloadArtifacts = useCallback(() => setArtifactsReloadKey((current) => current + 1), []);

  const setPlan = useCallback((next: SetStateAction<ChatSessionPlanDetail | null>) => {
    const code = sessionCodeRef.current;
    if (typeof next !== "function" && next && next.sessionCode !== code) return;
    // The local plan is authoritative (e.g. a just-approved plan); discard any
    // in-flight read that could resolve with an older DRAFT document.
    planRequestRef.current += 1;
    setPlanState((current) => {
      const previous = current.sessionCode === code ? current.plan : null;
      const plan = typeof next === "function" ? next(previous) : next;
      // An approval response from a session the user already left must not
      // overwrite the plan of the session that is active now.
      if (plan && plan.sessionCode !== code) return current;
      if (current.sessionCode === code && current.plan === plan && current.error === null && !current.loading) {
        return current;
      }
      return { sessionCode: code, plan, loading: false, error: null };
    });
  }, []);

  return {
    plan,
    planLoading,
    planError,
    artifacts,
    artifactsLoading,
    artifactsError,
    reloadPlan,
    reloadArtifacts,
    setPlan,
  };
}
