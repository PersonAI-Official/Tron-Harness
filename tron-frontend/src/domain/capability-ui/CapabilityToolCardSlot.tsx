import {
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";

import { cn } from "@/lib/utils";

import { CapabilitySlotEntries } from "./CapabilitySlotEntries";
import {
  resolveCapabilitySlotEntries,
  useCapabilitySlotEntries,
} from "./slotRegistry";
import type {
  CapabilityToolResult,
  RouteInfo,
} from "./types";

export interface CapabilityToolCardSlotProps {
  /** Optional wrapper class for the tool card block. */
  className?: string;
  /** Route info forwarded to the matched slot component. */
  route?: RouteInfo;
  /** Tool result for `chat.tool-card`. */
  toolResult?: CapabilityToolResult;
  /** Fallback view (default: raw JSON view). */
  fallback?: ReactNode;
  /** Tool name to match for `chat.tool-card` (default: `toolResult.toolName`). */
  matchTool?: string;
  /** Stable per-instance key (tool call id) for the raw toggle state. */
  slotKey?: string;
}

function DefaultToolResultFallback({ toolResult }: { toolResult?: CapabilityToolResult }) {
  if (!toolResult) return null;
  return (
    <div
      data-capability-tool-fallback=""
      className="min-w-0 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] p-3 text-xs text-[var(--color-on-surface)]"
    >
      <div className="mb-1 flex items-baseline gap-2">
        <span className="font-medium">{toolResult.toolName}</span>
        {toolResult.callName && toolResult.callName !== toolResult.toolName ? (
          <span className="opacity-60">{toolResult.callName}</span>
        ) : null}
      </div>
      <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-words font-mono text-xs">
        {typeof toolResult.result === "string" ? toolResult.result : JSON.stringify(toolResult.result, null, 2)}
      </pre>
    </div>
  );
}

/**
 * Dedicated `chat.tool-card` outlet. Owns the "查看原始 JSON" fallback toggle
 * that used to live in the generic `SlotOutlet`: hosts mount this component for
 * a tool result and it renders the first policy-matched capability card, or
 * the host fallback when nothing matches / while raw JSON is shown.
 */
export function CapabilityToolCardSlot({
  className,
  route,
  toolResult,
  fallback,
  matchTool,
  slotKey,
}: CapabilityToolCardSlotProps): ReactNode {
  const entries = useCapabilitySlotEntries();
  const { t } = useTranslation("capability");

  const resolved = useMemo(
    () => resolveCapabilitySlotEntries(entries, {
      name: "chat.tool-card",
      toolResult,
      matchTool,
    }),
    [entries, toolResult, matchTool],
  );

  const toolInstanceKey = slotKey ?? toolResult?.toolCallId ?? toolResult?.toolName ?? "";
  const [rawView, setRawView] = useState<{ key: string; raw: boolean }>({
    key: toolInstanceKey,
    raw: false,
  });
  const showRaw = rawView.key === toolInstanceKey && rawView.raw;

  const fallbackContent = fallback !== undefined
    ? fallback
    : <DefaultToolResultFallback toolResult={toolResult} />;

  if (resolved.length === 0) return <>{fallbackContent}</>;

  return (
    <div
      data-capability-slot="chat.tool-card"
      className={cn("flex min-w-0 flex-col gap-1", className)}
    >
      <div className="flex items-center justify-end">
        <button
          type="button"
          data-capability-raw-toggle=""
          aria-pressed={showRaw}
          className="rounded-md border border-[var(--color-outline-variant)] bg-transparent px-1.5 py-0.5 text-[11px] text-[var(--color-on-surface-variant,var(--color-on-surface))] transition-colors hover:bg-[color-mix(in_srgb,var(--color-on-surface)_8%,transparent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onClick={() => setRawView({ key: toolInstanceKey, raw: !showRaw })}
        >
          {showRaw ? t("slot.hideRaw") : t("slot.viewRaw")}
        </button>
      </div>
      {showRaw ? fallbackContent : (
        <CapabilitySlotEntries
          name="chat.tool-card"
          route={route}
          toolResult={toolResult}
          matchTool={matchTool}
        />
      )}
    </div>
  );
}

export default CapabilityToolCardSlot;
