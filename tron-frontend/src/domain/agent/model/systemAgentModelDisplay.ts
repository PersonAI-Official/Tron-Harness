import type { SystemAgentModelRecord } from "./AgentManagementModel";

export interface SystemAgentModelPresentation {
  accessPlatform: string | null;
  displayName: string;
  rawModelId: string;
}

/** Split a `provider/model` identifier into its leading provider and remaining model ID. */
export function splitSystemAgentModelId(modelId: string): {
  provider: string | null;
  rawModelId: string;
} {
  const trimmed = modelId.trim();
  const slashIndex = trimmed.indexOf("/");
  if (slashIndex <= 0 || slashIndex === trimmed.length - 1) {
    return { provider: null, rawModelId: trimmed };
  }
  const provider = trimmed.slice(0, slashIndex).trim();
  const rawModelId = trimmed.slice(slashIndex + 1).trim();
  if (!provider || !rawModelId || /\s/.test(provider)) {
    return { provider: null, rawModelId: trimmed };
  }
  return { provider, rawModelId };
}

/** Derive provider grouping and clean display name for a system-agent model record. */
export function systemAgentModelPresentation(
  model: Pick<SystemAgentModelRecord, "modelId" | "displayName">,
): SystemAgentModelPresentation {
  const trimmedId = model.modelId.trim();
  const { provider, rawModelId } = splitSystemAgentModelId(trimmedId);
  const rawDisplay = model.displayName.trim();
  const displayName = !rawDisplay
    ? rawModelId || trimmedId
    : provider && rawDisplay === trimmedId
      ? rawModelId
      : rawDisplay;
  return {
    accessPlatform: provider,
    displayName,
    rawModelId,
  };
}

/** Count normalized display names across a model list to detect collisions. */
export function countNormalizedDisplayNames<T>(
  items: readonly T[],
  getDisplayName: (item: T) => string,
): Map<string, number> {
  const counts = new Map<string, number>();
  for (const item of items) {
    const key = getDisplayName(item).trim().toLowerCase();
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return counts;
}

/** Return a raw model ID suffix when multiple items share the same display name. */
export function duplicateModelDisambiguator(
  displayName: string,
  modelName: string | null | undefined,
  counts: ReadonlyMap<string, number> | undefined,
): string | null {
  const normalized = displayName.trim().toLowerCase();
  if (!normalized || (counts?.get(normalized) ?? 0) <= 1) return null;
  const trimmedModelName = modelName?.trim() ?? "";
  if (!trimmedModelName) return null;
  const { rawModelId } = splitSystemAgentModelId(trimmedModelName);
  const candidate = rawModelId || trimmedModelName;
  return candidate !== displayName.trim() ? candidate : trimmedModelName;
}

/**
 * Strip a leading vendor label from a catalog model display name, such as the
 * `DeepSeek: ` prefix in `DeepSeek: DeepSeek V4.1 Flash`.
 */
export function stripModelDisplayVendorPrefix(displayName: string): string {
  const trimmed = displayName.trim();
  const match = /^[^:：]+[:：]\s*(.+)$/.exec(trimmed);
  return match?.[1].trim() || trimmed;
}

/** Build a multi-line tooltip with display name, provider, model ID, and vendor. */
export function formatModelOptionTitle({
  displayName,
  accessPlatform,
  modelName,
  upstreamVendorName,
}: {
  displayName: string;
  accessPlatform?: string | null;
  modelName?: string | null;
  upstreamVendorName?: string | null;
}): string {
  const normalizedDisplay = displayName.trim();
  const trimmedModelName = modelName?.trim() ?? "";
  return [
    normalizedDisplay,
    accessPlatform && accessPlatform !== upstreamVendorName ? accessPlatform : null,
    trimmedModelName && trimmedModelName !== normalizedDisplay ? trimmedModelName : null,
    upstreamVendorName,
  ]
    .filter(Boolean)
    .join("\n");
}
