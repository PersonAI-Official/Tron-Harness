import type { ChatUsageSummary, ChatStepUsage } from "../api/chatApi";
import type { ChatTokenUsage } from "./ChatModel";

function count(value: unknown): number | null {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

/** Usage of one committed model step; steps that reported no input/output stay null. */
export function chatStepTokenUsage(step: ChatStepUsage | null): ChatTokenUsage | null {
  const inputTokens = count(step?.inputTokens);
  const outputTokens = count(step?.outputTokens);
  if (inputTokens === null || outputTokens === null) return null;
  return {
    cachedInputTokens: count(step?.cachedInputTokens),
    inputTokens,
    outputTokens,
    reasoningTokens: count(step?.reasoningTokens),
    totalTokens: inputTokens + outputTokens,
  };
}

/**
 * Session totals of `usage-summary`: every committed model step. The backend
 * sums cached and reasoning tokens only over the steps that reported them, so
 * a zero total whose latest step reports none means no provider reported them
 * and both stay null (the panels show them as unavailable).
 */
export function chatUsageFromSummary(summary: ChatUsageSummary | null): ChatTokenUsage | null {
  if (!summary || !(summary.steps > 0)) return null;
  const inputTokens = count(summary.inputTokens);
  const outputTokens = count(summary.outputTokens);
  if (inputTokens === null || outputTokens === null) return null;
  const cachedInputTokens = count(summary.cachedInputTokens);
  const reasoningTokens = count(summary.reasoningTokens);
  return {
    cachedInputTokens: cachedInputTokens !== null && (cachedInputTokens > 0 || summary.latest?.cachedInputTokens != null)
      ? cachedInputTokens : null,
    inputTokens,
    outputTokens,
    reasoningTokens: reasoningTokens !== null && (reasoningTokens > 0 || summary.latest?.reasoningTokens != null)
      ? reasoningTokens : null,
    totalTokens: inputTokens + outputTokens,
  };
}

/** Usage of the most recent finished model step; null when no step reported usage. */
export function latestChatUsageFromSummary(summary: ChatUsageSummary | null): ChatTokenUsage | null {
  return chatStepTokenUsage(summary?.latest ?? null);
}

/** Committed usage as the usage panels consume it; null while unavailable. */
export interface ChatUsageSummaryView {
  /** Session usage over every committed model step; null when none reported usage. */
  usage: ChatTokenUsage | null;
  /** Usage of the most recent committed step; the fallback of the latest request display. */
  latestUsage: ChatTokenUsage | null;
}
