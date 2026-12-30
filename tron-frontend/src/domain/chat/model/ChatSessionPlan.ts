import { getUserTimeZone } from "@/shared/lib/userTimeZone";
import type { ChatSession } from "./ChatModel";

export type ChatSessionPlanStatus = "DRAFT" | "APPROVED" | "SUPERSEDED";

export type ChatSessionArtifactAction = "preview" | "open" | "reveal" | "save";

/** Persisted plan metadata; the Markdown body lives only on the detail shape. */
export interface ChatSessionPlanSummary {
  planId: string;
  sessionCode: string;
  title: string;
  summary: string | null;
  status: ChatSessionPlanStatus;
  revision: number;
  approvedRevision: number | null;
  approvedAt: string | null;
  byteSize: number;
  createdAt: string;
  updatedAt: string;
}

export interface ChatSessionPlanDetail extends ChatSessionPlanSummary {
  content: string;
}

/** One delivered file of a session, ready to map onto the shared artifact UI. */
export interface ChatSessionArtifactItem {
  runCode: string;
  id: string;
  display: string;
  description?: string | null;
  mediaType?: string | null;
  byteSize?: number | null;
  actions: ChatSessionArtifactAction[];
}

export interface ApproveChatSessionPlanResponse {
  plan: ChatSessionPlanSummary;
  session: ChatSession;
}

export type ChatSessionPlanBadgeVariant = "warning" | "success" | "secondary";

export function chatSessionPlanStatusVariant(status: ChatSessionPlanStatus): ChatSessionPlanBadgeVariant {
  if (status === "DRAFT") return "warning";
  if (status === "APPROVED") return "success";
  return "secondary";
}

export function formatChatSessionPlanTime(value: string | null | undefined, locale?: string): string {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  try {
    return new Intl.DateTimeFormat(locale || undefined, {
      timeZone: getUserTimeZone(),
      dateStyle: "medium",
      timeStyle: "short",
    }).format(date);
  } catch {
    return date.toLocaleString();
  }
}

export function chatSessionPlanDownloadFileName(plan: Pick<ChatSessionPlanDetail, "title">): string {
  const safeTitle = plan.title
    .replace(/[\\/:*?"<>|\u0000-\u001f]/g, " ")
    .replace(/\s+/g, " ")
    .replace(/^[.\s]+|[.\s]+$/g, "")
    .slice(0, 80);
  return `${safeTitle || "plan"}.md`;
}

/**
 * Saves the Markdown body through a temporary Blob URL instead of handing the
 * raw content to the window; the URL is revoked after the download starts.
 */
export function downloadChatSessionPlanMarkdown(plan: Pick<ChatSessionPlanDetail, "title" | "content">): void {
  if (
    typeof document === "undefined"
    || typeof URL === "undefined"
    || typeof URL.createObjectURL !== "function"
    || typeof Blob === "undefined"
  ) {
    throw new Error("Blob download is unavailable");
  }
  const blob = new Blob([plan.content], { type: "text/markdown;charset=utf-8" });
  const objectUrl = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = objectUrl;
  anchor.download = chatSessionPlanDownloadFileName(plan);
  anchor.rel = "noopener";
  anchor.style.display = "none";
  document.body.appendChild(anchor);
  try {
    anchor.click();
  } finally {
    anchor.remove();
    window.setTimeout(() => URL.revokeObjectURL(objectUrl), 0);
  }
}
