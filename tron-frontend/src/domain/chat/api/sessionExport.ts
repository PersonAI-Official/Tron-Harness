import {
  buildTranscriptWorkTimeline,
  historyMessages,
  messageSenderIsHuman,
  type SessionHistory,
} from "@personai/agent-ui-chat-core";
import { isApiError, requestApi } from "@/shared/api/httpClient";
import type { ChatSession } from "../model";

const HISTORY_PAGE_SIZE = 100;
const MAX_HISTORY_PAGES = 200;

export interface ExportedSessionEntry {
  role: "user" | "assistant";
  content: string;
}

export interface SessionExportLabels {
  user: string;
  assistant: string;
}

export type SessionExportOutcome = "saved" | "cancelled" | "empty";

type SaveFilePickerWindow = Window & {
  showSaveFilePicker?: (options?: {
    suggestedName?: string;
    types?: Array<{
      description?: string;
      accept: Record<string, string[]>;
    }>;
  }) => Promise<{
    createWritable: () => Promise<{
      write: (data: string | Blob) => Promise<void>;
      close: () => Promise<void>;
    }>;
  }>;
};

/**
 * Derive a filesystem-safe `.md` filename from the session title.
 */
export function buildSessionExportFileName(title: string): string {
  const cleaned = title
    .replace(/[\u0000-\u001f\u007f\\/:*?"<>|]+/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .replace(/\.+$/, "")
    .slice(0, 120)
    .trim();
  const base = cleaned && cleaned !== "." && cleaned !== ".." ? cleaned : "chat-session";
  return /\.md$/i.test(base) ? base : `${base}.md`;
}

function dedupeById<T extends { id: string }>(items: T[]): T[] {
  const seen = new Set<string>();
  const result: T[] = [];
  for (const item of items) {
    if (seen.has(item.id)) continue;
    seen.add(item.id);
    result.push(item);
  }
  return result;
}

function mergeHistoryPages(pages: SessionHistory[]): SessionHistory {
  const newest = pages[pages.length - 1];
  const messages = dedupeById(pages.flatMap((page) => page.records.messages));
  messages.sort(
    (left, right) =>
      left.createdAtMs - right.createdAtMs
      || (left.outputIndex ?? Number.MAX_SAFE_INTEGER) - (right.outputIndex ?? Number.MAX_SAFE_INTEGER),
  );
  return {
    sessionId: newest.sessionId,
    version: newest.version,
    nextCursor: null,
    canDeleteTurns: newest.canDeleteTurns,
    runs: dedupeById(pages.flatMap((page) => page.runs)),
    records: {
      steps: dedupeById(pages.flatMap((page) => page.records.steps)),
      messages,
      toolInvocations: dedupeById(pages.flatMap((page) => page.records.toolInvocations)),
      interactions: dedupeById(pages.flatMap((page) => page.records.interactions)),
    },
    pendingInteractions: dedupeById(pages.flatMap((page) => page.pendingInteractions)),
    activeRuns: dedupeById(pages.flatMap((page) => page.activeRuns)),
  };
}

async function fetchFullSessionHistory(
  sessionCode: string,
  workspaceCode?: string | null,
): Promise<SessionHistory> {
  const queryParams = workspaceCode ? { workspaceCode } : undefined;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    const pages: SessionHistory[] = [];
    let cursor: SessionHistory["nextCursor"] = null;
    try {
      for (let pageIndex = 0; pageIndex < MAX_HISTORY_PAGES; pageIndex += 1) {
        const page: SessionHistory = await requestApi<SessionHistory>(
          "POST /api/v1/chats/sessions/{sessionCode}/history/query",
          {
            pathParams: { sessionCode },
            queryParams,
            body: { size: HISTORY_PAGE_SIZE, cursor },
          },
        );
        pages.push(page);
        if (!page.nextCursor) break;
        cursor = page.nextCursor;
      }
      pages.reverse();
      return mergeHistoryPages(pages);
    } catch (error) {
      if (attempt === 0 && isApiError(error) && error.status === 409) {
        continue;
      }
      throw error;
    }
  }
  throw new Error("Failed to read session history");
}

/**
 * Keep only human user messages and each completed turn's final agent reply.
 * Intermediate commentary, reasoning, tool invocations, and task notices are excluded.
 */
export function extractExportableSessionEntries(history: SessionHistory): ExportedSessionEntry[] {
  const messages = historyMessages(history);
  const timeline = buildTranscriptWorkTimeline(messages, {
    debugEventsByRunCode: new Map(),
    waitingForModelAnchorMessageCode: "",
    workRailsByMessageCode: new Map(),
  });
  const finalMessageIds = new Set<string>();
  for (const runs of [...timeline.before.values(), ...timeline.after.values()]) {
    for (const run of runs) {
      if (run.finalMessageId) finalMessageIds.add(run.finalMessageId);
    }
  }

  const entries: ExportedSessionEntry[] = [];
  for (const message of messages) {
    const content = message.content.trim();
    if (!content) continue;
    if (message.role === "USER" && messageSenderIsHuman(message) && !message.interactionResponse) {
      entries.push({ role: "user", content });
    } else if (message.role === "ASSISTANT" && finalMessageIds.has(message.messageId)) {
      entries.push({ role: "assistant", content });
    }
  }
  return entries;
}

export function formatSessionMarkdown(
  title: string,
  entries: ExportedSessionEntry[],
  labels: SessionExportLabels,
): string {
  const heading = title.replace(/[\r\n]+/g, " ").trim() || "Chat Session";
  const sections = entries.map((entry) => {
    const roleLabel = entry.role === "user" ? labels.user : labels.assistant;
    return `## ${roleLabel}\n\n${entry.content}`;
  });
  return `# ${heading}\n\n${sections.join("\n\n---\n\n")}\n`;
}

async function saveMarkdownFile(fileName: string, content: string): Promise<"saved" | "cancelled"> {
  const desktop = window.tronDesktop;
  if (desktop?.invoke) {
    const result = await desktop.invoke("session:exportMarkdown", {
      suggestedName: fileName,
      content,
    }) as { status?: string; message?: string } | null | undefined;
    if (result?.status === "cancelled") return "cancelled";
    if (result?.status === "saved") return "saved";
    throw new Error(result?.message || "Failed to save markdown file");
  }

  const picker = (window as SaveFilePickerWindow).showSaveFilePicker;
  if (typeof picker === "function") {
    try {
      const handle = await picker({
        suggestedName: fileName,
        types: [
          {
            description: "Markdown",
            accept: { "text/markdown": [".md"] },
          },
        ],
      });
      const writable = await handle.createWritable();
      await writable.write(content);
      await writable.close();
      return "saved";
    } catch (error) {
      if (error instanceof DOMException && error.name === "AbortError") {
        return "cancelled";
      }
      throw error;
    }
  }

  const blob = new Blob([content], { type: "text/markdown;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = fileName;
  anchor.rel = "noopener";
  anchor.style.display = "none";
  document.body.appendChild(anchor);
  try {
    anchor.click();
    return "saved";
  } finally {
    anchor.remove();
    URL.revokeObjectURL(url);
  }
}

export async function exportChatSessionToMarkdown(
  session: ChatSession,
  labels: SessionExportLabels,
): Promise<SessionExportOutcome> {
  const history = await fetchFullSessionHistory(session.sessionCode, session.workspaceCode);
  const entries = extractExportableSessionEntries(history);
  if (entries.length === 0) return "empty";
  const markdown = formatSessionMarkdown(session.title, entries, labels);
  const fileName = buildSessionExportFileName(session.title);
  return saveMarkdownFile(fileName, markdown);
}
