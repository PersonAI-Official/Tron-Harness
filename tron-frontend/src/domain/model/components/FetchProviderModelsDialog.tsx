import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, RefreshCw, Search, X } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogClose, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Spinner } from "@/components/ui/spinner";
import {
  discoverConfiguredProviderModels,
  fetchProviderPresetModels,
  type ConfiguredProviderModelType,
  type ConfiguredProviderProtocol,
} from "@/domain/model/api/configuredProviderApi";
import { cn } from "@/shared/lib/utils";
import {
  discoveredModelToDraft,
  formatContextTokens,
  isMediaModel,
  presetModelToDraft,
  type ProviderHeaderDraft,
  type ProviderModelDraft,
} from "./configuredProviderForm";

type SourceTab = "live" | "preset";
type TypeFilter = "all" | "chat" | "embedding" | "rerank" | "media";

interface CatalogCandidate {
  draft: ProviderModelDraft;
  ownedBy?: string | null;
}

export interface FetchProviderModelsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  providerId?: string | null;
  providerType?: string | null;
  presetId?: string | null;
  protocol: ConfiguredProviderProtocol;
  baseUrl: string;
  apiKey: string;
  headers: ProviderHeaderDraft[];
  existingModels: ProviderModelDraft[];
  onConfirmAdd: (models: ProviderModelDraft[]) => void;
}

function classifyType(modelType: ConfiguredProviderModelType): Exclude<TypeFilter, "all"> {
  if (modelType === "Text") return "chat";
  if (modelType === "TextEmbedding" || modelType === "MultimodalEmbedding") return "embedding";
  if (modelType === "TextRerank" || modelType === "MultimodalRerank") return "rerank";
  return "media";
}

function isValidBaseUrl(raw: string): boolean {
  try {
    const url = new URL(raw.trim());
    return ["http:", "https:"].includes(url.protocol) && !url.username && !url.password && !url.search && !url.hash;
  } catch {
    return false;
  }
}

export function FetchProviderModelsDialog({
  open,
  onOpenChange,
  providerId,
  providerType,
  presetId,
  protocol,
  baseUrl,
  apiKey,
  headers,
  existingModels,
  onConfirmAdd,
}: FetchProviderModelsDialogProps) {
  const { t } = useTranslation("pages");
  const text = (key: string) => t(`configuredProviders.${key}`);
  const hasPreset = Boolean(presetId);

  const [source, setSource] = useState<SourceTab>("live");
  const [liveCandidates, setLiveCandidates] = useState<CatalogCandidate[]>([]);
  const [presetCandidates, setPresetCandidates] = useState<CatalogCandidate[]>([]);
  const [liveLoading, setLiveLoading] = useState(false);
  const [presetLoading, setPresetLoading] = useState(false);
  const [liveError, setLiveError] = useState("");
  const [presetError, setPresetError] = useState("");
  const [search, setSearch] = useState("");
  const [typeFilter, setTypeFilter] = useState<TypeFilter>("all");
  const [hideExisting, setHideExisting] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());

  const existingIds = useMemo(
    () => new Set(existingModels.map((model) => model.modelId.trim()).filter(Boolean)),
    [existingModels],
  );

  const fetchLive = useCallback(async (signal?: AbortSignal) => {
    if (!isValidBaseUrl(baseUrl)) {
      setLiveCandidates([]);
      setLiveError(text("validation.baseUrl"));
      setLiveLoading(false);
      return;
    }
    const headerEntries = headers.map((header) => [header.name.trim(), header.value] as const);
    if (headerEntries.some(([name, value]) => !name || /[\r\n\0]/.test(value))) {
      setLiveCandidates([]);
      setLiveError(text("validation.headers"));
      setLiveLoading(false);
      return;
    }
    setLiveLoading(true);
    setLiveError("");
    try {
      const response = await discoverConfiguredProviderModels({
        providerId: providerId ?? null,
        providerType: providerType ?? null,
        protocol,
        baseUrl: baseUrl.trim(),
        apiKey: apiKey.trim() || null,
        requestHeaders: Object.fromEntries(headerEntries),
      }, signal);
      if (signal?.aborted) return;
      setLiveCandidates(
        response.models.map((item) => ({
          draft: discoveredModelToDraft(item, protocol),
          ownedBy: item.ownedBy,
        })),
      );
    } catch (reason) {
      if (signal?.aborted) return;
      setLiveError(reason instanceof Error ? reason.message : text("errors.discover"));
    } finally {
      if (!signal?.aborted) setLiveLoading(false);
    }
  }, [apiKey, baseUrl, headers, protocol, providerId, providerType]);

  const fetchPreset = useCallback(async (signal?: AbortSignal) => {
    if (!presetId) return;
    setPresetLoading(true);
    setPresetError("");
    try {
      const items = await fetchProviderPresetModels(presetId, signal);
      if (signal?.aborted) return;
      const deduped = new Map<string, CatalogCandidate>();
      for (const item of items) {
        if (!deduped.has(item.modelId)) {
          deduped.set(item.modelId, { draft: presetModelToDraft(item, protocol) });
        }
      }
      setPresetCandidates(Array.from(deduped.values()));
    } catch (reason) {
      if (signal?.aborted) return;
      setPresetError(reason instanceof Error ? reason.message : text("errors.catalog"));
    } finally {
      if (!signal?.aborted) setPresetLoading(false);
    }
  }, [presetId, protocol]);

  useEffect(() => {
    if (!open) return;
    setSource("live");
    setSearch("");
    setTypeFilter("all");
    setHideExisting(false);
    setSelectedIds(new Set());
    const controller = new AbortController();
    void fetchLive(controller.signal);
    if (presetId) {
      void fetchPreset(controller.signal);
    }
    return () => controller.abort();
  }, [open]);

  const activeCandidates = source === "live" ? liveCandidates : presetCandidates;
  const activeLoading = source === "live" ? liveLoading : presetLoading;
  const activeError = source === "live" ? liveError : presetError;

  const availableTypes = useMemo(() => {
    const set = new Set<Exclude<TypeFilter, "all">>();
    for (const candidate of activeCandidates) {
      set.add(classifyType(candidate.draft.modelType));
    }
    return set;
  }, [activeCandidates]);

  const candidateMap = useMemo(() => {
    const map = new Map<string, CatalogCandidate>();
    for (const candidate of liveCandidates) map.set(candidate.draft.modelId, candidate);
    for (const candidate of presetCandidates) {
      if (!map.has(candidate.draft.modelId)) map.set(candidate.draft.modelId, candidate);
    }
    return map;
  }, [liveCandidates, presetCandidates]);

  const filteredCandidates = useMemo(() => {
    const query = search.trim().toLowerCase();
    return activeCandidates.filter(({ draft, ownedBy }) => {
      if (hideExisting && existingIds.has(draft.modelId)) return false;
      if (typeFilter !== "all" && classifyType(draft.modelType) !== typeFilter) return false;
      if (!query) return true;
      return `${draft.modelId} ${draft.name} ${ownedBy ?? ""}`.toLowerCase().includes(query);
    });
  }, [activeCandidates, existingIds, hideExisting, search, typeFilter]);

  const selectableFilteredIds = useMemo(
    () => filteredCandidates
      .map((item) => item.draft.modelId)
      .filter((id) => !existingIds.has(id)),
    [existingIds, filteredCandidates],
  );

  function toggleModel(modelId: string) {
    if (existingIds.has(modelId)) return;
    setSelectedIds((current) => {
      const next = new Set(current);
      if (next.has(modelId)) next.delete(modelId);
      else next.add(modelId);
      return next;
    });
  }

  function selectAllFiltered() {
    setSelectedIds((current) => {
      const next = new Set(current);
      for (const id of selectableFilteredIds) next.add(id);
      return next;
    });
  }

  function clearSelection() {
    setSelectedIds(new Set());
  }

  function handleConfirm() {
    const additions: ProviderModelDraft[] = [];
    for (const id of selectedIds) {
      if (existingIds.has(id)) continue;
      const candidate = candidateMap.get(id);
      if (candidate) additions.push(candidate.draft);
    }
    if (additions.length > 0) {
      onConfirmAdd(additions);
    }
    onOpenChange(false);
  }

  const filterOptions: Array<{ value: TypeFilter; label: string }> = [
    { value: "all", label: text("discover.filters.all") },
    ...(availableTypes.has("chat") ? [{ value: "chat" as const, label: text("discover.filters.chat") }] : []),
    ...(availableTypes.has("embedding") ? [{ value: "embedding" as const, label: text("discover.filters.embedding") }] : []),
    ...(availableTypes.has("rerank") ? [{ value: "rerank" as const, label: text("discover.filters.rerank") }] : []),
    ...(availableTypes.has("media") ? [{ value: "media" as const, label: text("discover.filters.media") }] : []),
  ];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        showCloseButton={false}
        className="flex max-h-[min(84vh,44rem)] w-[min(96vw,48rem)] max-w-none flex-col gap-0 overflow-hidden p-0 sm:max-w-none"
      >
        <div className="flex items-center justify-between gap-3 border-b border-[var(--color-outline-variant)] px-5 py-3.5">
          <div className="flex min-w-0 items-center gap-3">
            <DialogTitle className="truncate">{text("discover.title")}</DialogTitle>
            {hasPreset && (
              <div className="inline-flex rounded-md border border-[var(--color-outline-variant)] p-0.5" role="tablist">
                <button
                  type="button"
                  role="tab"
                  aria-selected={source === "live"}
                  onClick={() => { setSource("live"); setTypeFilter("all"); }}
                  className={cn(
                    "rounded-sm px-2.5 py-1 text-xs font-medium transition-colors",
                    source === "live"
                      ? "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]"
                      : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
                  )}
                >
                  {text("discover.sourceLive")}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={source === "preset"}
                  onClick={() => { setSource("preset"); setTypeFilter("all"); }}
                  className={cn(
                    "rounded-sm px-2.5 py-1 text-xs font-medium transition-colors",
                    source === "preset"
                      ? "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]"
                      : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
                  )}
                >
                  {text("discover.sourcePreset")}
                </button>
              </div>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-1">
            {source === "live" && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={liveLoading}
                onClick={() => void fetchLive()}
              >
                <RefreshCw aria-hidden="true" className={cn("size-3.5", liveLoading && "animate-spin")} />
                {text("discover.refetch")}
              </Button>
            )}
            <DialogClose
              render={
                <Button type="button" aria-label={t("common:actions.close")} size="icon-sm" variant="ghost" />
              }
            >
              <X aria-hidden="true" className="size-4" />
            </DialogClose>
          </div>
        </div>

        <div className="space-y-2.5 border-b border-[var(--color-outline-variant)] px-5 py-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative min-w-[12rem] flex-1">
              <Search
                aria-hidden="true"
                className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-[var(--color-on-surface-variant)]"
              />
              <Input
                aria-label={text("discover.searchPlaceholder")}
                className="pl-8"
                placeholder={text("discover.searchPlaceholder")}
                value={search}
                onChange={(event) => setSearch(event.currentTarget.value)}
              />
            </div>
            <Button
              type="button"
              size="sm"
              variant={hideExisting ? "secondary" : "outline"}
              aria-pressed={hideExisting}
              onClick={() => setHideExisting((current) => !current)}
            >
              {text("discover.hideExisting")}
            </Button>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5">
              {availableTypes.size > 1 && filterOptions.map((option) => (
                <Button
                  key={option.value}
                  type="button"
                  size="sm"
                  variant={typeFilter === option.value ? "secondary" : "ghost"}
                  onClick={() => setTypeFilter(option.value)}
                  className="h-7 px-2.5 text-xs"
                >
                  {option.label}
                </Button>
              ))}
            </div>
            <div className="flex items-center gap-1">
              <Button
                type="button"
                size="sm"
                variant="ghost"
                className="h-7 px-2 text-xs"
                disabled={selectableFilteredIds.length === 0}
                onClick={selectAllFiltered}
              >
                {text("discover.selectAll")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                className="h-7 px-2 text-xs"
                disabled={selectedIds.size === 0}
                onClick={clearSelection}
              >
                {text("discover.clearSelection")}
              </Button>
            </div>
          </div>
        </div>

        <ScrollArea className="min-h-[16rem] flex-1">
          <div className="divide-y divide-[var(--color-outline-variant)]/60 px-2 py-1">
            {activeLoading ? (
              <div className="flex items-center justify-center gap-2 py-16 text-sm text-[var(--color-on-surface-variant)]" role="status">
                <Spinner size={16} />
                {text("discover.loading")}
              </div>
            ) : activeError ? (
              <div role="alert" className="flex flex-col items-center justify-center gap-3 px-6 py-14 text-center">
                <p className="max-w-md break-words text-sm text-[var(--color-error)]">{activeError}</p>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => { if (source === "live") void fetchLive(); else void fetchPreset(); }}
                >
                  {text("actions.retry")}
                </Button>
              </div>
            ) : filteredCandidates.length === 0 ? (
              <div className="py-16 text-center text-sm text-[var(--color-on-surface-variant)]">
                {text("discover.empty")}
              </div>
            ) : (
              filteredCandidates.map(({ draft, ownedBy }) => {
                const alreadyAdded = existingIds.has(draft.modelId);
                const checked = alreadyAdded || selectedIds.has(draft.modelId);
                const contextLabel = !isMediaModel(draft.modelType)
                  ? formatContextTokens(draft.contextWindowTokens)
                  : null;
                const showName = draft.name.trim() && draft.name.trim() !== draft.modelId;
                return (
                  <button
                    key={draft.modelId}
                    type="button"
                    disabled={alreadyAdded}
                    aria-pressed={checked}
                    onClick={() => toggleModel(draft.modelId)}
                    className={cn(
                      "flex w-full items-center gap-3 rounded-md px-3 py-2 text-left transition-colors",
                      alreadyAdded
                        ? "cursor-default opacity-60"
                        : "hover:bg-[var(--color-hover-surface)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--color-focus-ring)]",
                      !alreadyAdded && checked && "bg-[var(--color-secondary-container)]/50",
                    )}
                  >
                    <span
                      aria-hidden="true"
                      className={cn(
                        "flex size-4 shrink-0 items-center justify-center rounded-[3px] border transition-colors",
                        checked
                          ? "border-primary bg-primary text-primary-foreground"
                          : "border-input bg-background",
                      )}
                    >
                      {checked && <Check className="size-3" strokeWidth={3} />}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate font-mono text-sm text-[var(--color-on-surface)]">
                          {draft.modelId}
                        </span>
                        {ownedBy && (
                          <span className="hidden shrink-0 text-xs text-[var(--color-on-surface-variant)] sm:inline">
                            {ownedBy}
                          </span>
                        )}
                      </div>
                      {showName && (
                        <div className="truncate text-xs text-[var(--color-on-surface-variant)]">
                          {draft.name}
                        </div>
                      )}
                    </div>
                    <div className="flex shrink-0 flex-wrap items-center justify-end gap-1.5">
                      <Badge variant="outline" className="text-[11px]">
                        {text(`modelTypes.${draft.modelType}`)}
                      </Badge>
                      {contextLabel && (
                        <Badge variant="outline" className="font-mono text-[11px]">
                          {contextLabel}
                        </Badge>
                      )}
                      {draft.reasoning && (
                        <Badge variant="secondary" className="text-[11px]">
                          {text("models.reasoningBadge")}
                        </Badge>
                      )}
                      {draft.modelType === "Text" && draft.inputCapabilities.includes("Image") && (
                        <Badge variant="secondary" className="text-[11px]">
                          {text("inputs.Image")}
                        </Badge>
                      )}
                      {alreadyAdded && (
                        <Badge variant="outline" className="text-[11px]">
                          {text("catalog.added")}
                        </Badge>
                      )}
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </ScrollArea>

        <div className="flex items-center justify-between gap-3 border-t border-[var(--color-outline-variant)] px-5 py-3">
          <span className="text-xs tabular-nums text-[var(--color-on-surface-variant)]">
            {t("configuredProviders.discover.selectedCount", { count: selectedIds.size })}
          </span>
          <div className="flex items-center gap-2">
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              {text("actions.cancel")}
            </Button>
            <Button type="button" disabled={selectedIds.size === 0} onClick={handleConfirm}>
              {selectedIds.size > 0
                ? t("configuredProviders.discover.confirmAddCount", { count: selectedIds.size })
                : text("discover.confirmAdd")}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
