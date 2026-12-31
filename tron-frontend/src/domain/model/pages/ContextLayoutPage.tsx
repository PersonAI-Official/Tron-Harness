import { useEffect, useMemo, useState } from "react";
import { GripVertical, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { TextInput } from "@/components/forms";
import { Button } from "@/components/ui/button";
import { InfoTooltip } from "@/components/info-tooltip";
import { PageHeader } from "@/shared";
import { contextBlockName } from "@/shared/context/contextBlockPresentation";
import { ContextBlockHelp } from "@/shared/context/ContextBlockHelp";
import { ContextCompressionLabel } from "@/shared/context/ContextCompressionLabel";
import {
  fetchContextLayout,
  updateContextLayout,
  type ContextCompactionPolicy,
  type ContextLayoutState,
} from "../api/contextLayoutApi";
import { contextBlockColor } from "../components/context-layout/contextBlockColors";
import { BudgetShareControl } from "../components/context-layout/BudgetShareControl";
import { allocateContextShares } from "../components/context-layout/contextShares";
import { ContextBudgetPreview } from "../components/context-layout/ContextBudgetPreview";

export function ContextLayoutPage() {
  const { t, i18n } = useTranslation("pages");
  const [layout, setLayout] = useState<ContextLayoutState | null>(null);
  const [order, setOrder] = useState<string[]>([]);
  const [shares, setShares] = useState<Record<string, number>>({});
  const [previewWindow, setPreviewWindow] = useState(1_000_000);
  const [previewOutputReserve, setPreviewOutputReserve] = useState(65_536);
  const [compactionTriggerRatioBps, setCompactionTriggerRatioBps] = useState<number | null>(8_500);
  const [historyRecentTurns, setHistoryRecentTurns] = useState<number | null>(2);
  const [historyRecentTurnsDraft, setHistoryRecentTurnsDraft] = useState("2");
  const [resetOpen, setResetOpen] = useState(false);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [highlightedId, setHighlightedId] = useState<string | null>(null);
  const [draggedId, setDraggedId] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true); setError(""); setNotice("");
    fetchContextLayout(controller.signal).then(result => {
      if (controller.signal.aborted) return;
      setLayout(result);
      setOrder(result.order);
      setShares(result.shares ?? {});
      setCompactionTriggerRatioBps(result.compaction?.triggerRatioBps ?? 8_500);
      const turns = result.historyRecentTurns ?? 2;
      setHistoryRecentTurns(turns);
      setHistoryRecentTurnsDraft(String(turns));
    }).catch((reason: unknown) => {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : t("contextLayout.loadFailed"));
    }).finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [refreshKey, t]);

  const blocksById = useMemo(() => new Map((layout?.blocks ?? []).map(block => [block.id, block])), [layout]);
  const compactionValid = Number.isSafeInteger(compactionTriggerRatioBps)
    && compactionTriggerRatioBps !== null
    && compactionTriggerRatioBps >= 1
    && compactionTriggerRatioBps <= 10_000;
  const historyRecentTurnsValid = Number.isSafeInteger(historyRecentTurns)
    && historyRecentTurns !== null
    && historyRecentTurns >= 1
    && historyRecentTurns <= 512;
  const currentCompaction: ContextCompactionPolicy | null = compactionTriggerRatioBps !== null
    ? { triggerRatioBps: compactionTriggerRatioBps }
    : null;
  const changed = layout !== null && (
    JSON.stringify(order) !== JSON.stringify(layout.order)
    || JSON.stringify(shares) !== JSON.stringify(layout.shares)
    || compactionTriggerRatioBps !== layout.compaction.triggerRatioBps
    || historyRecentTurns !== layout.historyRecentTurns
  );
  const canReset = layout?.defaults != null && (
    JSON.stringify(order) !== JSON.stringify(layout.defaults.order)
    || JSON.stringify(shares) !== JSON.stringify(layout.defaults.shares)
    || compactionTriggerRatioBps !== layout.defaults.compaction.triggerRatioBps
    || historyRecentTurns !== layout.defaults.historyRecentTurns
  );
  const total = Object.values(shares).reduce((sum, value) => sum + value, 0);
  const protocolShareValid = Number.isSafeInteger(shares.protocol) && shares.protocol >= 1 && shares.protocol <= 10_000;
  const valid = total <= 10_000
    && protocolShareValid
    && order.every(id => Number.isSafeInteger(shares[id]) && shares[id] >= 1 && shares[id] <= 10_000)
    && Object.keys(shares).length === order.length + 1
    && compactionValid
    && historyRecentTurnsValid;
  const number = new Intl.NumberFormat(i18n.language);

  function moveBlock(sourceId: string, targetId: string) {
    setOrder(current => {
      const from = current.indexOf(sourceId); const to = current.indexOf(targetId);
      if (from <= 0 || to <= 0) return current;
      const next = [...current]; next.splice(from, 1); next.splice(to, 0, sourceId); return next;
    });
  }
  function removeBlock(id: string) {
    setOrder(current => current.filter(value => value !== id));
    setShares(current => { const next = { ...current }; delete next[id]; return next; });
  }
  function reset() {
    if (!layout?.defaults || saving) return;
    setOrder([...layout.defaults.order]);
    setShares({ ...layout.defaults.shares });
    setCompactionTriggerRatioBps(layout.defaults.compaction.triggerRatioBps);
    setHistoryRecentTurns(layout.defaults.historyRecentTurns);
    setHistoryRecentTurnsDraft(String(layout.defaults.historyRecentTurns));
    setDraggedId(null);
    setError("");
    setNotice(t("contextLayout.resetDraft"));
  }
  async function save() {
    if (!layout || saving || !changed || !currentCompaction) return;
    if (!valid) { setError(t("contextLayout.totalRequired")); return; }
    setSaving(true); setError(""); setNotice("");
    try {
      const updated = await updateContextLayout({
        revision: layout.revision,
        order,
        shares,
        compaction: currentCompaction,
        historyRecentTurns: historyRecentTurns ?? undefined,
      });
      setLayout(updated);
      setOrder(updated.order);
      setShares(updated.shares);
      setCompactionTriggerRatioBps(updated.compaction.triggerRatioBps);
      setHistoryRecentTurns(updated.historyRecentTurns);
      setHistoryRecentTurnsDraft(String(updated.historyRecentTurns));
    } catch (reason) { setError(reason instanceof Error ? reason.message : t("contextLayout.saveFailed")); }
    finally { setSaving(false); }
  }
  const columns = "grid-cols-2 items-center gap-3 @min-[54rem]:grid-cols-[minmax(0,1fr)_4rem_9rem_10rem_6rem] @min-[72rem]:grid-cols-[minmax(0,1fr)_4.5rem_10rem_16rem_9rem] @min-[72rem]:gap-5";
  const mobileLabel = (label: string) => <span className="mb-1 block text-xs text-[var(--color-on-surface-variant)] @min-[54rem]:hidden">{label}</span>;
  const inputBudget = Math.max(0, previewWindow - Math.min(previewWindow, Math.max(0, previewOutputReserve)));
  const tokenPreview = allocateContextShares(shares, inputBudget);
  const protocolBlock = blocksById.get("protocol");
  const protocolName = protocolBlock?.displayName || contextBlockName("protocol", t);
  const budgets = [
    { id: "protocol", name: protocolName, share: shares.protocol ?? 0, tokens: tokenPreview.protocol ?? 0 },
    ...order.map(id => ({ id, name: blocksById.get(id)?.displayName || contextBlockName(id, t), share: shares[id] ?? 0, tokens: tokenPreview[id] ?? 0 })),
  ];
  const admissibleTokens = budgets.reduce((sum, item) => sum + item.tokens, 0);
  const compactionThresholdTokens = compactionTriggerRatioBps != null
    ? Math.floor((admissibleTokens * compactionTriggerRatioBps) / 10_000)
    : null;

  return (
    <div className="@container min-w-0">
      <PageHeader title={t("contextLayout.title")} actions={<>
        <Button variant="outline" disabled={loading || saving || !canReset} onClick={() => setResetOpen(true)}>{t("contextLayout.reset")}</Button>
        <Button variant="outline" disabled={loading || saving} onClick={() => setRefreshKey(value => value + 1)}>{t("contextLayout.refresh")}</Button>
        <Button disabled={loading || saving || !changed || !valid} onClick={() => void save()}>{saving ? t("contextLayout.saving") : t("contextLayout.save")}</Button>
      </>} />
      {error ? <p role="alert" className="mb-4 text-sm text-[var(--color-error)]">{error}</p> : null}
      {notice ? <p role="status" className="mb-4 text-sm text-[var(--color-success)]">{notice}</p> : null}
      {loading ? <p role="status" className="py-10 text-sm text-[var(--color-on-surface-variant)]">{t("contextLayout.loading")}</p> : null}
      {!loading && order.length > 0 ? <>
        <ContextBudgetPreview
          budgets={budgets}
          windowTokens={previewWindow}
          onWindowChange={setPreviewWindow}
          outputReserveTokens={previewOutputReserve}
          onOutputReserveChange={setPreviewOutputReserve}
          compaction={currentCompaction ?? undefined}
          highlightedId={highlightedId}
          onHighlightChange={setHighlightedId}
        />
        <section aria-label={t("contextLayout.compactionTitle")} className="mb-3 divide-y divide-[var(--color-outline-variant)] rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)]">
          <div
            onMouseEnter={() => setHighlightedId("protocol")}
            onMouseLeave={() => setHighlightedId(null)}
            onFocusCapture={() => setHighlightedId("protocol")}
            onBlurCapture={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setHighlightedId(null); }}
            className="grid grid-cols-2 items-center gap-3 px-4 py-3 hover:bg-[var(--color-hover-surface)] @min-[54rem]:grid-cols-[minmax(0,1fr)_10rem_6rem] @min-[72rem]:grid-cols-[minmax(0,1fr)_16rem_9rem] @min-[72rem]:gap-5"
          >
            <div className="col-span-2 flex min-w-0 items-center gap-2 @min-[54rem]:col-span-1">
              <span aria-hidden="true" className="size-2.5 shrink-0 rounded-[2px]" style={{ background: contextBlockColor("protocol") }} />
              <span className="truncate text-sm font-medium" title={protocolName}>{protocolName}</span>
              <ContextBlockHelp name={protocolName} description={protocolBlock?.description} updateMode={protocolBlock?.updateMode} />
              <span className="shrink-0 rounded px-1.5 py-0.5 text-[10px] text-[var(--color-on-surface-variant)] ring-1 ring-inset ring-[var(--color-outline-variant)]">{t("contextLayout.protocolBadge")}</span>
            </div>
            <div className="min-w-0">
              <BudgetShareControl
                value={shares.protocol ?? null}
                disabled={saving}
                label={t("contextLayout.ratioLimitFor", { name: protocolName })}
                placeholder="5"
                onChange={value => { setShares(current => ({ ...current, protocol: value ?? 0 })); setError(""); setNotice(""); }}
              />
            </div>
            <div className="min-w-0 text-right text-sm tabular-nums text-[var(--color-on-surface-variant)]" title={t("contextLayout.estimatedTokensHelp")}>
              {number.format(tokenPreview.protocol ?? 0)} tokens
            </div>
          </div>
          <div className="grid grid-cols-2 items-center gap-3 px-4 py-3 @min-[54rem]:grid-cols-[minmax(0,1fr)_10rem_6rem] @min-[72rem]:grid-cols-[minmax(0,1fr)_16rem_9rem] @min-[72rem]:gap-5">
            <div className="col-span-2 flex min-w-0 items-center gap-2 @min-[54rem]:col-span-1">
              <span className="text-sm font-medium">{t("contextLayout.compactionTitle")}</span>
              <InfoTooltip ariaLabel={t("contextLayout.compactionTitle")}>
                <p className="max-w-[22rem] whitespace-normal text-xs leading-5">{t("contextLayout.compactionHelp")}</p>
              </InfoTooltip>
            </div>
            <div className="min-w-0">
              <BudgetShareControl
                value={compactionTriggerRatioBps}
                disabled={saving}
                label={t("contextLayout.compactionRatioLabel")}
                placeholder="85"
                onChange={value => { setCompactionTriggerRatioBps(value); setError(""); setNotice(""); }}
              />
            </div>
            <div className="min-w-0 text-right text-sm tabular-nums text-[var(--color-on-surface-variant)]">
              {compactionThresholdTokens != null ? `${number.format(compactionThresholdTokens)} tokens` : "—"}
            </div>
          </div>
          <div className="grid grid-cols-2 items-center gap-3 px-4 py-3 @min-[54rem]:grid-cols-[minmax(0,1fr)_10rem_6rem] @min-[72rem]:grid-cols-[minmax(0,1fr)_16rem_9rem] @min-[72rem]:gap-5">
            <div className="col-span-2 flex min-w-0 items-center gap-2 @min-[54rem]:col-span-1">
              <span className="text-sm font-medium">{t("contextLayout.historyRecentTurnsTitle")}</span>
              <InfoTooltip ariaLabel={t("contextLayout.historyRecentTurnsTitle")}>
                <p className="max-w-[22rem] whitespace-normal text-xs leading-5">{t("contextLayout.historyRecentTurnsHelp")}</p>
              </InfoTooltip>
            </div>
            <div className="min-w-0">
              <TextInput
                aria-label={t("contextLayout.historyRecentTurnsLabel")}
                aria-invalid={!historyRecentTurnsValid || undefined}
                disabled={saving}
                type="text"
                inputMode="numeric"
                placeholder="2"
                value={historyRecentTurnsDraft}
                onChange={event => {
                  const raw = event.target.value;
                  if (!/^\d*$/.test(raw)) return;
                  setHistoryRecentTurnsDraft(raw);
                  setHistoryRecentTurns(raw ? Number(raw) : null);
                  setError("");
                  setNotice("");
                }}
              />
            </div>
            <div className="min-w-0 text-right text-sm tabular-nums text-[var(--color-on-surface-variant)]">
              {t("contextLayout.historyRecentTurnsRange")}
            </div>
          </div>
        </section>
        <div className="overflow-x-auto">
          <section data-settings-section aria-label={t("contextLayout.title")} className="min-w-0 overflow-hidden rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)]">
            <div className={`hidden @min-[54rem]:grid ${columns} border-b border-[var(--color-outline-variant)] px-4 py-2.5 text-xs text-[var(--color-on-surface-variant)]`}>
              <span className="pl-6">{t("contextLayout.blockColumn")}</span>
              <span className="text-center">{t("contextLayout.updateMode")}</span>
              <span className="flex items-center justify-center gap-1">{t("contextLayout.compressionColumn")} <InfoTooltip ariaLabel={t("contextLayout.compressionColumn")}>{t("contextLayout.compressionHelp")}</InfoTooltip></span>
              <span className="flex items-center justify-end gap-1">{t("contextLayout.allocationColumn")} <InfoTooltip ariaLabel={t("contextLayout.allocationColumn")}>{t("contextLayout.allocationHelp")}</InfoTooltip></span>
              <span className="text-right">{t("contextLayout.estimatedTokens")}</span>
            </div>
            <ol className="divide-y divide-[var(--color-outline-variant)]" aria-label={t("contextLayout.title")}>
              {order.map((id, index) => {
                const block = blocksById.get(id);
                const movable = id !== "seed_prompt_prefix";
                const name = block?.displayName || contextBlockName(id, t);
                return <li key={id}
                  onMouseEnter={() => setHighlightedId(id)} onMouseLeave={() => setHighlightedId(null)}
                  onFocusCapture={() => setHighlightedId(id)}
                  onBlurCapture={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setHighlightedId(null); }}
                  onDragOver={event => {
                    if (!movable || saving || !draggedId || draggedId === id) return;
                    event.preventDefault(); event.dataTransfer.dropEffect = "move";
                  }}
                  onDrop={event => {
                    if (!movable || saving || !draggedId) return;
                    event.preventDefault(); moveBlock(draggedId, id); setDraggedId(null);
                  }}
                  className={`group grid ${columns} min-h-11 px-4 py-1.5 hover:bg-[var(--color-hover-surface)] focus-visible:outline-2 focus-visible:outline-[var(--color-focus-ring)] ${draggedId === id ? "opacity-50" : ""}`}>
                  <div className="col-span-2 flex min-w-0 items-center gap-2 @min-[54rem]:col-span-1">
                    <span className="flex w-4 shrink-0 justify-center">{movable ? <Button
                      variant="ghost" size="icon-xs" disabled={saving} draggable={!saving}
                      aria-label={t("contextLayout.reorderBlock", { name })}
                      className="cursor-grab text-[var(--color-on-surface-variant)] opacity-40 group-hover:opacity-90 focus-visible:opacity-100 active:cursor-grabbing"
                      onKeyDown={event => {
                        if (saving || !event.altKey) return;
                        if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                          event.preventDefault(); const target = order[index + (event.key === "ArrowUp" ? -1 : 1)]; if (target) moveBlock(id, target);
                        }
                      }}
                      onDragStart={event => {
                        if (saving) { event.preventDefault(); return; }
                        event.dataTransfer.effectAllowed = "move"; event.dataTransfer.setData("text/plain", id); setDraggedId(id);
                      }}
                      onDragEnd={() => setDraggedId(null)}
                    ><GripVertical aria-hidden="true" /></Button> : null}</span>
                    <span aria-hidden="true" className="size-2.5 shrink-0 rounded-[2px]" style={{ background: contextBlockColor(id) }} />
                    <span className="truncate text-sm font-medium" title={name}>{name}</span>
                    <ContextBlockHelp name={name} description={block?.description} updateMode={block?.updateMode} />
                    {block?.plugin ? <span className="shrink-0 rounded px-1.5 py-0.5 text-[10px] text-[var(--color-on-surface-variant)] ring-1 ring-inset ring-[var(--color-outline-variant)]" title={block.providerId ?? undefined}>{t("contextLayout.plugin")}</span> : null}
                    {block?.unavailable ? <Button variant="ghost" size="icon-xs" disabled={saving} aria-label={t("contextLayout.removeUnavailable", { name })} onClick={() => removeBlock(id)}><Trash2 /></Button> : null}
                  </div>
                  <div className="min-w-0 text-xs text-[var(--color-on-surface-variant)] @min-[54rem]:text-center">{mobileLabel(t("contextLayout.updateMode"))}{t(`contextLayout.updateModes.${block?.updateMode ?? "Unspecified"}`)}</div>
                  <div className="min-w-0">{mobileLabel(t("contextLayout.compressionColumn"))}<ContextCompressionLabel name={name} compression={block?.compression} unavailable={block?.unavailable} /></div>
                  <div className="min-w-0">{mobileLabel(t("contextLayout.allocationColumn"))}<BudgetShareControl value={shares[id] ?? null} disabled={saving} label={t("contextLayout.ratioLimitFor", { name })} placeholder="0"
                    onChange={value => { setShares(current => ({ ...current, [id]: value ?? 0 })); setError(""); setNotice(""); }} /></div>
                  <div className="min-w-0 text-sm tabular-nums text-[var(--color-on-surface-variant)] @min-[54rem]:text-right" title={t("contextLayout.estimatedTokensHelp")}>{mobileLabel(t("contextLayout.estimatedTokens"))}{number.format(tokenPreview[id] ?? 0)}</div>
                </li>;
              })}
            </ol>
          </section>
        </div>
      </> : null}
      <ConfirmDialog
        open={resetOpen}
        tone="default"
        pending={loading || saving}
        title={t("contextLayout.resetTitle")}
        description={t("contextLayout.resetDescription")}
        cancelText={t("contextLayout.resetCancel")}
        confirmText={t("contextLayout.resetConfirm")}
        onCancel={() => setResetOpen(false)}
        onConfirm={() => { reset(); setResetOpen(false); }}
      />
    </div>
  );
}
