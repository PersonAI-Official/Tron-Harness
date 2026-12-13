import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ToolExecutionMode } from "@tron/chat-core";
import { useToast } from "@/components/ui/toast";
import type { ChatSession } from "../model";
import { updateChatSession } from "./useChatSessionGroupList";

const defaultModeStorageKey = "tron.chat.executionMode.default";

function readDefaultMode(): ToolExecutionMode {
  try {
    // Plan mode is per-session (or per-draft); it must never become the
    // default for every new conversation.
    return localStorage.getItem(defaultModeStorageKey) === "AUTO_APPROVE"
      ? "AUTO_APPROVE"
      : "CONTROLLED";
  } catch {
    return "CONTROLLED";
  }
}

export function useChatExecutionMode(
  session: ChatSession | undefined,
  draftCode: string,
  onSessionUpdated: (session: ChatSession) => void,
) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const [defaultMode, setDefaultMode] = useState<ToolExecutionMode>(readDefaultMode);
  const [draftModes, setDraftModes] = useState<Record<string, ToolExecutionMode>>({});
  const [draftPlans, setDraftPlans] = useState<Record<string, boolean>>({});
  const planMode = draftCode ? !!draftPlans[draftCode] : !!session?.planMode;
  const [saving, setSaving] = useState(false);
  const savePending = useRef(false);
  const mode = draftCode ? draftModes[draftCode] ?? defaultMode : session?.executionMode ?? defaultMode;
  const rememberDefault = useCallback((next: ToolExecutionMode) => {
    setDefaultMode(next);
    try { localStorage.setItem(defaultModeStorageKey, next); } catch { /* Storage may be unavailable. */ }
  }, []);
  const save = useCallback(async (code: string, patch: { executionMode?: ToolExecutionMode; planMode?: boolean }) => {
    if (savePending.current) return false;
    savePending.current = true;
    setSaving(true);
    try {
      const updated = await updateChatSession(code, patch);
      onSessionUpdated(updated);
      return (patch.planMode === undefined || !!updated.planMode === patch.planMode)
        && (patch.executionMode === undefined || updated.executionMode === patch.executionMode);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("chat.management.composer.executionModeSaveFailed"));
      return false;
    } finally {
      savePending.current = false;
      setSaving(false);
    }
  }, [onSessionUpdated, t, toast]);
  const changeMode = useCallback(async (next: ToolExecutionMode) => {
    if (savePending.current || next === mode) return;
    if (draftCode) {
      setDraftModes((current) => ({ ...current, [draftCode]: next }));
    } else if (!session || !(await save(session.sessionCode, { executionMode: next }))) return;
    rememberDefault(next);
  }, [draftCode, mode, rememberDefault, save, session]);
  const applyPlan = useCallback(async (next: boolean, code?: string) => {
    if (savePending.current) return false;
    if (code) return save(code, { planMode: next });
    if (!draftCode) return false;
    setDraftPlans((current) => ({ ...current, [draftCode]: next }));
    return true;
  }, [draftCode, save]);
  return { mode, planMode, saving, changeMode, applyPlan };
}
