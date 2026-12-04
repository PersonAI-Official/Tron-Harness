import { useTranslation } from "react-i18next";
import { contextBlockColor } from "./contextBlockColors";
import { InfoTooltip } from "@/components/info-tooltip";
import { ContextWindowInput, outputReservePresets } from "./ContextWindowInput";
import type { ContextCompactionPolicy } from "../../api/contextLayoutApi";

export interface PreviewBudget {
  id: string;
  name: string;
  share: number;
  tokens: number;
}

const UNALLOCATED_SEGMENT_ID = "__unallocated_reserve__";
const OUTPUT_RESERVE_SEGMENT_ID = "__output_reserve__";

export function ContextBudgetPreview({
  budgets,
  windowTokens,
  onWindowChange,
  outputReserveTokens,
  onOutputReserveChange,
  compaction,
  highlightedId,
  onHighlightChange,
}: {
  budgets: PreviewBudget[];
  windowTokens: number;
  onWindowChange: (tokens: number) => void;
  outputReserveTokens: number;
  onOutputReserveChange: (tokens: number) => void;
  compaction?: ContextCompactionPolicy;
  highlightedId: string | null;
  onHighlightChange: (id: string | null) => void;
}) {
  const { t, i18n } = useTranslation("pages");
  const number = new Intl.NumberFormat(i18n.language, { notation: "compact", maximumFractionDigits: 1 });
  const exactNumber = new Intl.NumberFormat(i18n.language);
  const clampedOutput = Math.min(windowTokens, Math.max(0, outputReserveTokens));
  const inputBudget = Math.max(0, windowTokens - clampedOutput);
  const percentage = (tokens: number) => `${Number((windowTokens > 0 ? (tokens / windowTokens) * 100 : 0).toFixed(2))}%`;
  const totalShare = budgets.reduce((sum, budget) => sum + budget.share, 0);
  const validShares = budgets.every(budget => Number.isSafeInteger(budget.share) && budget.share >= 1 && budget.share <= 10_000);
  const reserveExcess = outputReserveTokens >= windowTokens;
  const validationMessage = reserveExcess
    ? t("contextLayout.outputReserveExcess")
    : totalShare > 10_000
      ? t("contextLayout.shareExcess", { value: (totalShare - 10_000) / 100 })
      : !validShares ? t("contextLayout.positiveShareRequired") : null;

  const allocatedInputTokens = budgets.reduce((sum, budget) => sum + budget.tokens, 0);
  const unallocatedTokens = !validationMessage && totalShare < 10_000
    ? Math.max(0, inputBudget - allocatedInputTokens)
    : 0;
  const compactionTriggerTokens = compaction && !validationMessage && allocatedInputTokens > 0
    ? Math.floor((allocatedInputTokens * compaction.triggerRatioBps) / 10_000)
    : null;
  const compactionLinePercent = compactionTriggerTokens != null && windowTokens > 0
    ? Math.min(100, Math.max(0, (compactionTriggerTokens / windowTokens) * 100))
    : null;

  interface BarSegment {
    id: string;
    name: string;
    tokens: number;
    widthPercent: number;
    background: string;
    textClass: string;
  }

  const blockSegments: BarSegment[] = budgets
    .filter(budget => budget.tokens > 0 && windowTokens > 0)
    .map(budget => ({
      id: budget.id,
      name: budget.name,
      tokens: budget.tokens,
      widthPercent: (budget.tokens / windowTokens) * 100,
      background: contextBlockColor(budget.id),
      textClass: "text-[var(--color-inverse-on-surface)]",
    }));

  const unallocatedSegment: BarSegment | null = unallocatedTokens > 0 && windowTokens > 0
    ? {
        id: UNALLOCATED_SEGMENT_ID,
        name: t("contextLayout.unallocatedSegment"),
        tokens: unallocatedTokens,
        widthPercent: (unallocatedTokens / windowTokens) * 100,
        background: "repeating-linear-gradient(-45deg, var(--color-surface-container-high), var(--color-surface-container-high) 4px, var(--color-outline-variant) 4px, var(--color-outline-variant) 8px)",
        textClass: "text-[var(--color-on-surface)]",
      }
    : null;

  const outputSegment: BarSegment | null = clampedOutput > 0 && windowTokens > 0
    ? {
        id: OUTPUT_RESERVE_SEGMENT_ID,
        name: t("contextLayout.outputReserveSegment"),
        tokens: clampedOutput,
        widthPercent: (clampedOutput / windowTokens) * 100,
        background: "color-mix(in oklab, var(--color-on-surface-variant) 28%, var(--color-surface-container-highest))",
        textClass: "text-[var(--color-on-surface)]",
      }
    : null;

  const segments: BarSegment[] = [
    ...blockSegments,
    ...(unallocatedSegment ? [unallocatedSegment] : []),
    ...(outputSegment ? [outputSegment] : []),
  ];

  const active = segments.find(segment => segment.id === highlightedId);
  const label = (segment: BarSegment) => `${segment.name} · ${number.format(segment.tokens)} tokens · ${percentage(segment.tokens)}`;

  return (
    <section aria-label={t("contextLayout.previewTitle")} className="mb-3 min-w-0 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] p-4">
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2 text-sm font-medium">
          {t("contextLayout.previewTitle")}
          <InfoTooltip ariaLabel={t("contextLayout.previewTitle")}>{t("contextLayout.previewHelp")}</InfoTooltip>
        </div>
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs text-[var(--color-on-surface-variant)]">
          <div className="flex items-center gap-2">
            <span>{t("contextLayout.previewWindow")}</span>
            <ContextWindowInput value={windowTokens} onChange={onWindowChange} />
            <span>tokens</span>
          </div>
          <div className="flex items-center gap-2">
            <span>{t("contextLayout.outputReserve")}</span>
            <ContextWindowInput
              value={outputReserveTokens}
              onChange={onOutputReserveChange}
              presets={outputReservePresets}
              min={0}
              max={100_000_000}
              ariaLabel={t("contextLayout.outputReserve")}
              widthClass="w-32"
            />
            <span>tokens</span>
          </div>
        </div>
      </div>
      <div role="status" className="mb-2 flex min-h-5 flex-wrap items-center gap-x-3 gap-y-1 text-xs tabular-nums text-[var(--color-on-surface-variant)]">
        <span>{t("contextLayout.inputBudgetSummary", { value: exactNumber.format(inputBudget) })}</span>
        <span className={validationMessage ? "text-[var(--color-error)]" : ""}>{t("contextLayout.totalShare", { value: totalShare / 100 })}</span>
        <span>{t("contextLayout.previewBlockCount", { count: budgets.length })}</span>
        {validationMessage ? <span className="text-[var(--color-error)]">{validationMessage}</span> : null}
        {!validationMessage && totalShare < 10_000 ? (
          <span>{t("contextLayout.shareUnallocated", { value: (10_000 - totalShare) / 100 })} ({number.format(unallocatedTokens)})</span>
        ) : null}
        {compaction && compactionTriggerTokens != null ? (
          <span>{t("contextLayout.compactionStatus", { ratio: compaction.triggerRatioBps / 100, tokens: number.format(compactionTriggerTokens) })}</span>
        ) : null}
        {active ? <span className="truncate font-medium text-[var(--color-on-surface)]">{label(active)}</span> : null}
      </div>
      <div className="relative flex h-12 overflow-hidden rounded-md bg-[var(--color-outline-variant)]" aria-label={t("contextLayout.previewDetails")}>
        {segments.map(segment => (
          <button key={segment.id} type="button" className="min-w-0 shrink-0 overflow-hidden text-xs text-[var(--color-on-surface)] outline-none transition-opacity focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--color-focus-ring)]"
            style={{
              width: `${segment.widthPercent}%`,
              background: segment.background,
              opacity: highlightedId && highlightedId !== segment.id ? 0.35 : 1,
              boxShadow: "inset -1px 0 0 var(--color-elevated-surface)",
            }}
            title={label(segment)} aria-label={label(segment)}
            onMouseEnter={() => onHighlightChange(segment.id)} onMouseLeave={() => onHighlightChange(null)}
            onFocus={() => onHighlightChange(segment.id)} onBlur={() => onHighlightChange(null)}>
            {segment.widthPercent >= 6 ? <span className={`block truncate px-2 text-xs font-medium ${segment.textClass}`}>{segment.name}</span> : null}
          </button>
        ))}
        {compactionLinePercent != null ? (
          <div
            aria-hidden="true"
            title={t("contextLayout.compactionStatus", { ratio: compaction!.triggerRatioBps / 100, tokens: number.format(compactionTriggerTokens!) })}
            className="pointer-events-none absolute inset-y-0 z-10 w-0.5 -translate-x-1/2 bg-[var(--color-on-surface)]/80 shadow-[0_0_0_1px_var(--color-elevated-surface)]"
            style={{ left: `${compactionLinePercent}%` }}
          />
        ) : null}
      </div>
    </section>
  );
}
