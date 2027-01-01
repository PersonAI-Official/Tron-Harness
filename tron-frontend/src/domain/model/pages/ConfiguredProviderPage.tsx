import { useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router";
import { modelReadinessQueryKey } from "@/domain/model/hooks/useModelReadiness";
import { notifyModelProvidersUpdated } from "@/shared/lib/shellEvents";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { useToast } from "@/components/ui/toast";
import { SurfaceCard } from "@/shared";
import { ProviderPageHeader } from "@/domain/model/components/ProviderPageHeader";
import {
  createConfiguredProvider, deleteConfiguredProvider, fetchConfiguredProvider, fetchProviderPresets, testConfiguredProviderModel, updateConfiguredProvider, type ProviderPreset,
} from "@/domain/model/api/configuredProviderApi";
import { ConfiguredProviderFields } from "@/domain/model/components/ConfiguredProviderFields";
import { ConfiguredProviderModels, type ModelTestState } from "@/domain/model/components/ConfiguredProviderModels";
import { ProviderPresetPicker } from "@/domain/model/components/ProviderPresetPicker";
import {
  configuredProviderToDraft, emptyProviderDraft, hasValidationErrors, presetToDraft,
  providerDraftToPayload, supportsModelType, validateProviderDraftFields, type ConfiguredProviderDraft, type ProviderModelDraft,
} from "@/domain/model/components/configuredProviderForm";

export function CreateConfiguredProviderPage() {
  return <ConfiguredProviderPage />;
}

export function ConfiguredProviderPage({ providerId }: { providerId?: string }) {
  const { t } = useTranslation("pages");
  const text = (key: string) => t(`configuredProviders.${key}`);
  const navigate = useNavigate();
  const location = useLocation();
  const queryClient = useQueryClient();
  const toast = useToast();
  const [draft, setDraft] = useState<ConfiguredProviderDraft>(emptyProviderDraft);
  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [presetId, setPresetId] = useState<string | null>(null);
  const [modelSectionRevision, setModelSectionRevision] = useState(0);
  const [providerSelected, setProviderSelected] = useState(false);
  const [loading, setLoading] = useState(Boolean(providerId));
  const [loadError, setLoadError] = useState("");
  const [error, setError] = useState("");
  const [submitted, setSubmitted] = useState(false);
  const [focusState, setFocusState] = useState<{ rowId: string; nonce: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [revision, setRevision] = useState(0);
  const [testStates, setTestStates] = useState<Record<string, ModelTestState>>({});
  const testControllersRef = useRef<Record<string, AbortController>>({});

  useEffect(() => () => {
    Object.values(testControllersRef.current).forEach((controller) => controller.abort());
    testControllersRef.current = {};
  }, []);

  useEffect(() => {
    if (!providerId) return;
    const controller = new AbortController();
    fetchProviderPresets(controller.signal).then(setPresets).catch(() => {});
    return () => controller.abort();
  }, [providerId]);

  useEffect(() => {
    if (!providerId) return;
    const controller = new AbortController();
    setLoading(true);
    setLoadError("");
    fetchConfiguredProvider(providerId, controller.signal).then((record) => {
      if (!controller.signal.aborted) {
        setDraft(configuredProviderToDraft(record));
        setSubmitted(false);
      }
    }).catch((reason: unknown) => {
      if (!controller.signal.aborted) setLoadError(reason instanceof Error ? reason.message : "configuredProviders.errors.load");
    }).finally(() => {
      if (!controller.signal.aborted) setLoading(false);
    });
    return () => controller.abort();
  }, [providerId, revision]);

  function clearModelTests() {
    Object.values(testControllersRef.current).forEach((controller) => controller.abort());
    testControllersRef.current = {};
    setTestStates({});
  }

  function updateDraft(next: ConfiguredProviderDraft) {
    const connectionChanged = next.protocol !== draft.protocol
      || next.baseUrl !== draft.baseUrl
      || next.apiKey !== draft.apiKey
      || JSON.stringify(next.headers) !== JSON.stringify(draft.headers);
    if (connectionChanged) clearModelTests();
    setDraft(next);
  }

  function updateModels(models: ProviderModelDraft[]) {
    setTestStates((current) => {
      if (!Object.keys(current).length) return current;
      let changed = false;
      const next: Record<string, ModelTestState> = {};
      for (const model of models) {
        const state = current[model.rowId];
        if (!state) continue;
        const previous = draft.models.find((entry) => entry.rowId === model.rowId);
        const unchanged = previous
          && previous.modelId === model.modelId
          && previous.modelType === model.modelType
          && previous.dimension === model.dimension
          && previous.contextWindowTokens === model.contextWindowTokens
          && previous.maxOutputTokens === model.maxOutputTokens
          && previous.reasoning === model.reasoning
          && previous.supportsDeveloperRole === model.supportsDeveloperRole
          && previous.supportsResponseSteer === model.supportsResponseSteer;
        if (unchanged) {
          next[model.rowId] = state;
        } else {
          testControllersRef.current[model.rowId]?.abort();
          delete testControllersRef.current[model.rowId];
          changed = true;
        }
      }
      if (Object.keys(next).length !== Object.keys(current).length) changed = true;
      return changed ? next : current;
    });
    setDraft((current) => ({ ...current, models }));
  }

  async function testModel(model: ProviderModelDraft) {
    const setRowState = (state: ModelTestState) => {
      setTestStates((current) => ({ ...current, [model.rowId]: state }));
    };
    const modelId = model.modelId.trim();
    if (!modelId) { setRowState({ status: "failed", error: text("validation.modelId") }); return; }
    if (!supportsModelType(model.modelType, draft.protocol)) { setRowState({ status: "failed", error: text("validation.modelType") }); return; }
    try {
      const url = new URL(draft.baseUrl.trim());
      if (!["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
        setRowState({ status: "failed", error: text("validation.baseUrl") });
        return;
      }
    } catch {
      setRowState({ status: "failed", error: text("validation.baseUrl") });
      return;
    }
    const isEmbedding = ["TextEmbedding", "MultimodalEmbedding"].includes(model.modelType);
    const dimensionValue = model.dimension.trim();
    const dimension = isEmbedding && dimensionValue ? Number(dimensionValue) : null;
    if (isEmbedding && dimensionValue && (!/^\d+$/.test(dimensionValue) || !Number.isSafeInteger(dimension) || Number(dimension) < 1 || Number(dimension) > 4294967295)) {
      setRowState({ status: "failed", error: text("validation.dimension") });
      return;
    }
    const headerEntries = draft.headers.map((header) => [header.name.trim(), header.value] as const);
    if (headerEntries.some(([name, value]) => !name || /[\r\n\0]/.test(value))) {
      setRowState({ status: "failed", error: text("validation.headers") });
      return;
    }
    const context = model.contextWindowTokens.trim() ? Number(model.contextWindowTokens) : null;
    const output = model.maxOutputTokens.trim() ? Number(model.maxOutputTokens) : null;
    testControllersRef.current[model.rowId]?.abort();
    const controller = new AbortController();
    testControllersRef.current[model.rowId] = controller;
    setRowState({ status: "testing" });
    try {
      const result = await testConfiguredProviderModel({
        providerId: providerId ?? null,
        protocol: draft.protocol,
        baseUrl: draft.baseUrl.trim(),
        apiKey: draft.apiKey.trim() || null,
        requestHeaders: Object.fromEntries(headerEntries),
        modelId,
        modelType: model.modelType,
        dimension,
        contextWindowTokens: context && Number.isSafeInteger(context) && context > 0 ? context : null,
        maxOutputTokens: output && Number.isSafeInteger(output) && output > 0 ? output : null,
        reasoning: model.reasoning,
        supportsDeveloperRole: model.supportsDeveloperRole,
        supportsResponseSteer: model.supportsResponseSteer,
      }, controller.signal);
      if (!controller.signal.aborted) {
        setRowState({ status: result.ok ? "passed" : "failed", result });
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        setRowState({ status: "failed", error: reason instanceof Error ? reason.message : text("errors.test") });
      }
    } finally {
      if (testControllersRef.current[model.rowId] === controller) {
        delete testControllersRef.current[model.rowId];
      }
    }
  }

  async function save() {
    setSubmitted(true);
    const validation = validateProviderDraftFields(draft);
    if (hasValidationErrors(validation)) {
      if (validation.firstInvalidRowId) {
        setFocusState((current) => ({ rowId: validation.firstInvalidRowId!, nonce: (current?.nonce ?? 0) + 1 }));
      }
      setError(validation.firstError ? text(`validation.${validation.firstError}`) : "");
      return;
    }
    setError("");
    setBusy(true);
    try {
      const payload = providerDraftToPayload(draft);
      const record = providerId ? await updateConfiguredProvider(providerId, payload) : await createConfiguredProvider(payload);
      setDraft(configuredProviderToDraft(record));
      setSubmitted(false);
      notifyModelProvidersUpdated();
      void queryClient.invalidateQueries({ queryKey: modelReadinessQueryKey });
      const setupState = location.state as { from?: string; fromSetupGuide?: boolean } | null;
      const hasEnabledTextModel = record.enabled && record.models.some((model) => model.enabled && model.modelType === "Text");
      if (setupState?.fromSetupGuide && hasEnabledTextModel) {
        toast.success(text("savedAndReady"));
        navigate(setupState.from || "/workspace", { replace: true });
        return;
      }
      toast.success(text("saved"));
      navigate("/settings/model-providers", { replace: true });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : text("errors.save"));
    } finally { setBusy(false); }
  }

  async function remove() {
    if (!providerId) return;
    setBusy(true);
    setError("");
    try {
      await deleteConfiguredProvider(providerId);
      notifyModelProvidersUpdated();
      void queryClient.invalidateQueries({ queryKey: modelReadinessQueryKey });
      toast.success(text("deleted"));
      navigate("/settings/model-providers", { replace: true });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : text("errors.delete"));
    } finally { setBusy(false); setDeleteOpen(false); }
  }

  const validationErrors = submitted ? validateProviderDraftFields(draft) : null;
  const resolvedPresetId = presetId ?? (
    draft.providerType && draft.providerType !== "custom" && presets.some((preset) => preset.id === draft.providerType)
      ? draft.providerType
      : null
  );
  const typeName = draft.providerType === "custom" ? text("custom") : presets.find((preset) => preset.id === draft.providerType)?.name ?? (draft.providerType || text("providerTypeUnknown"));
  const title = providerId ? text("editTitle") : text("createTitle");
  return <>
    <ProviderPageHeader title={title}
      className={providerId ? undefined : "mb-2"}
      actions={providerId ? <Button variant="destructive" disabled={busy || loading || Boolean(loadError)} onClick={() => setDeleteOpen(true)}>{text("actions.delete")}</Button> : undefined} />
    <div className="max-w-5xl">
      {loading ? <p className="inline-flex items-center gap-2" role="status"><Spinner size={16} />{text("loading")}</p>
        : loadError ? <div role="alert" className="space-y-3"><p>{loadError === "configuredProviders.errors.load" ? t(loadError) : loadError}</p><Button variant="secondary" onClick={() => setRevision((value) => value + 1)}>{text("actions.retry")}</Button></div>
          : <SurfaceCard>
            <form noValidate className="space-y-6" onSubmit={(event) => { event.preventDefault(); if (!busy) void save(); }}>
              {!providerId && <ProviderPresetPicker disabled={busy}
                onSelectionPending={() => { clearModelTests(); setProviderSelected(false); setPresetId(null); setSubmitted(false); setError(""); }}
                onSelect={(preset) => { const next = preset ? presetToDraft(preset) : emptyProviderDraft(); if (next) { clearModelTests(); setDraft(next); setModelSectionRevision(value => value + 1); setPresetId(preset?.id ?? null); setProviderSelected(true); setSubmitted(false); setError(""); } }}
                onCreateFromExisting={(next) => { clearModelTests(); setDraft(next); setModelSectionRevision(value => value + 1); setPresetId(null); setProviderSelected(true); setSubmitted(false); setError(""); }} />}
              {(providerId || providerSelected) && <>
              {providerId && <div className="space-y-1 text-sm"><p className="font-medium">{text("providerType")}</p><p>{typeName}</p>{!draft.providerType && <select aria-label={text("providerType")} value="" onChange={(event) => setDraft((current) => ({ ...current, providerType: event.target.value || null }))} className="w-full rounded border bg-transparent p-2"><option value="">{text("providerTypeUnknown")}</option><option value="custom">{text("custom")}</option>{presets.filter((preset) => preset.supported).map((preset) => <option key={preset.id} value={preset.id}>{preset.name}</option>)}</select>}</div>}
              <ConfiguredProviderFields
                draft={draft}
                disabled={busy}
                validationErrors={validationErrors}
                onChange={updateDraft}
              />
              <ConfiguredProviderModels
                key={modelSectionRevision}
                providerId={providerId ?? null}
                providerType={draft.providerType}
                presetId={resolvedPresetId}
                models={draft.models}
                protocol={draft.protocol}
                baseUrl={draft.baseUrl}
                apiKey={draft.apiKey}
                headers={draft.headers}
                disabled={busy}
                modelsRequiredError={validationErrors?.modelsRequired ? text(`validation.${validationErrors.modelsRequired}`) : undefined}
                modelErrors={validationErrors?.models}
                focusRowId={focusState?.rowId}
                focusNonce={focusState?.nonce}
                testStates={testStates}
                onTestModel={(model) => void testModel(model)}
                onModelsImported={(count) => toast.success(t("configuredProviders.discover.importedToast", { count }))}
                onChange={updateModels}
              />
              </>}
              {error && <p role="alert" className="text-sm text-[var(--color-error)]">{error}</p>}
              <div className="flex justify-end"><Button type="submit" disabled={busy || (!providerId && !providerSelected)}>{text(busy ? "actions.saving" : "actions.save")}</Button></div>
            </form>
          </SurfaceCard>}
    </div>
    <ConfirmDialog open={deleteOpen} title={text("deleteTitle")} description={text("deleteDescription")}
      cancelText={text("actions.cancel")} confirmText={text("actions.delete")} pendingText={text("actions.deleting")}
      pending={busy} onCancel={() => setDeleteOpen(false)} onConfirm={() => void remove()} />
  </>;
}
