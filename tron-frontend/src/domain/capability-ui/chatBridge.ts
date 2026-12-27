import { chatWorkspaceForSession } from "@/shared/api/chatWorkspaceScope";

import { getCapabilityWorkspaceCode } from "./capabilityEnvironment";
import type { CapabilityUiContext } from "./types";
import { getCapabilityPageContext } from "./capabilityPageContext";
import { navigateCapability } from "./navigationBridge";

export const CAPABILITY_INSERT_DRAFT_EVENT = "tron:capability-insert-draft";
export const CAPABILITY_ATTACH_CONTEXT_EVENT = "tron:capability-attach-context";
export const OPEN_MAIN_ASSISTANT_EVENT = "tron:open-main-assistant";

export interface CapabilityInsertDraftDetail {
  packId: string;
  text: string;
  mode: "append" | "replace";
}

export interface CapabilityAttachContextDetail {
  packId: string;
  /** Best-effort surface id from the plugin payload or the active page context. */
  surfaceId?: string;
  context: Record<string, unknown>;
}

export interface CapabilityOpenAssistantDetail {
  packId: string;
  prefill?: string;
  autoSend?: boolean;
}

/**
 * Open (or create) a chat session. Matches the existing `/chats?sessionCode=`
 * route contract and appends the active workspace so the chat page resolves
 * the session inside the right workspace scope (P0-3 / P1-23).
 */
export function openCapabilitySession(sessionCode: string): void {
  if (typeof sessionCode !== "string" || !sessionCode.trim()) return;
  const params = new URLSearchParams({ sessionCode });
  // Prefer the workspace remembered for this exact session (set by the bridge
  // on create / by the host list) over the currently active one.
  const workspaceCode = chatWorkspaceForSession(sessionCode) ?? getCapabilityWorkspaceCode();
  if (workspaceCode) params.set("workspaceCode", workspaceCode);
  navigateCapability(`/chats?${params.toString()}`);
}

/**
 * Ask the host to open the floating main assistant window and optionally
 * prefill its composer. The host decides whether `autoSend` is allowed.
 */
export function openCapabilityAssistant(
  packId: string,
  options?: { prefill?: string; autoSend?: boolean },
): void {
  if (typeof window === "undefined") return;
  const detail: CapabilityOpenAssistantDetail = { packId };
  if (typeof options?.prefill === "string") detail.prefill = options.prefill;
  if (typeof options?.autoSend === "boolean") detail.autoSend = options.autoSend;
  window.dispatchEvent(new CustomEvent<CapabilityOpenAssistantDetail>(
    OPEN_MAIN_ASSISTANT_EVENT,
    { detail },
  ));
}

/**
 * Insert text into the active chat composer (never sends automatically).
 * The event is cancelable so the first visible AgentChatWindow can claim it.
 */
export function insertCapabilityDraft(
  packId: string,
  text: string,
  mode: "append" | "replace" = "append",
): void {
  if (typeof window === "undefined" || typeof text !== "string") return;
  const detail: CapabilityInsertDraftDetail = {
    packId,
    text,
    mode: mode === "replace" ? "replace" : "append",
  };
  window.dispatchEvent(new CustomEvent<CapabilityInsertDraftDetail>(
    CAPABILITY_INSERT_DRAFT_EVENT,
    { detail, cancelable: true },
  ));
}

/** Merge structured context into the active chat's page context snapshot. */
export function attachCapabilityContext(
  packId: string,
  context: Record<string, unknown>,
): void {
  if (typeof window === "undefined" || !context || typeof context !== "object") return;
  const detail: CapabilityAttachContextDetail = { packId, context };
  const explicitSurfaceId = typeof context.surfaceId === "string" ? context.surfaceId : null;
  const activeSurfaceId = getCapabilityPageContext()?.surfaceId ?? null;
  const surfaceId = explicitSurfaceId ?? activeSurfaceId;
  if (surfaceId) detail.surfaceId = surfaceId;
  window.dispatchEvent(new CustomEvent<CapabilityAttachContextDetail>(
    CAPABILITY_ATTACH_CONTEXT_EVENT,
    { detail, cancelable: true },
  ));
}

export function createCapabilityChat(packId: string): CapabilityUiContext["chat"] {
  return {
    openSession(sessionCode) {
      openCapabilitySession(sessionCode);
    },
    openAssistant(options) {
      openCapabilityAssistant(packId, options);
    },
    insertDraft(text, mode) {
      insertCapabilityDraft(packId, text, mode);
    },
    attachContext(context) {
      attachCapabilityContext(packId, context);
    },
  };
}
