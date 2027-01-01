import { useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertCircle, CheckCircle2, CloudDownload, Plus, Search, Square, SquareCheck } from "lucide-react";
import { Field, SelectInput, TextInput, ToggleSwitch } from "@/components/forms";
import { Combobox, ComboboxInput, ComboboxPopup, ComboboxList, ComboboxItem } from "@/components/ui/combobox";
import { SelectItem } from "@/components/ui/select";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Switch } from "@/components/ui/switch";
import { InfoTooltip } from "@/components/info-tooltip";
import { Spinner } from "@/components/ui/spinner";
import type {
  ConfiguredModelTestResult,
  ConfiguredProviderModelType,
  ConfiguredProviderProtocol,
  ProviderInputCapability,
} from "@/domain/model/api/configuredProviderApi";
import { normalizeReasoningEfforts } from "@/domain/model/constants/modelPageOptions";
import type { ReasoningEffort } from "@/domain/model/model";
import { cn } from "@/shared/lib/utils";
import {
  configuredProviderModelTypes,
  emptyProviderModel,
  formatContextTokens,
  isMediaModel,
  isMultimodalModel,
  reconcileResponseSteer,
  supportsModelType,
  type ProviderHeaderDraft,
  type ProviderModelDraft,
  type ProviderModelFieldErrors,
} from "./configuredProviderForm";
import { FetchProviderModelsDialog } from "./FetchProviderModelsDialog";
import { ReasoningEffortEditor } from "./ReasoningEffortEditor";

const invalidInputClass = "border-[var(--color-error)] focus-visible:border-[var(--color-error)] focus-visible:ring-[var(--color-error)]/25";

const contextWindowPresets = [
  { label: "64K", tokens: "64000" },
  { label: "128K", tokens: "128000" },
  { label: "200K", tokens: "200000" },
  { label: "256K", tokens: "256000" },
  { label: "512K", tokens: "512000" },
  { label: "1M", tokens: "1000000" },
  { label: "2M", tokens: "2000000" },
];

function ContextWindowInput({ value, onChange, label, disabled, invalid }: {
  value: string;
  onChange: (value: string) => void;
  label: string;
  disabled: boolean;
  invalid?: boolean;
}) {
  const { t, i18n } = useTranslation("pages");
  return (
    <Combobox items={contextWindowPresets} filter={null} disabled={disabled}
      value={contextWindowPresets.find(preset => preset.tokens === value) ?? null}
      inputValue={value} itemToStringLabel={preset => preset.tokens}
      onInputValueChange={(input, details) => {
        if (details.reason === "input-change" && /^\d*$/.test(input)) onChange(input);
      }}
      onValueChange={preset => { if (preset) onChange(preset.tokens); }}>
      <ComboboxInput
        aria-label={label}
        aria-invalid={invalid || undefined}
        inputMode="numeric"
        pattern="[0-9]*"
        className={cn(invalid && invalidInputClass)}
        placeholder={t("configuredProviders.models.contextPlaceholder")}
        triggerProps={{ "aria-label": t("configuredProviders.models.contextPresets") }}
      />
      <ComboboxPopup className="w-(--anchor-width)">
        <ComboboxList>{(preset: typeof contextWindowPresets[number]) => (
          <ComboboxItem key={preset.tokens} value={preset}>
            <span className="flex items-center justify-between gap-4">
              <span>{preset.label}</span>
              <span className="text-xs text-[var(--color-on-surface-variant)]">
                {new Intl.NumberFormat(i18n.language).format(Number(preset.tokens))} tokens
              </span>
            </span>
          </ComboboxItem>
        )}</ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}

function MultiInputCapabilities({ model, number, disabled, error, onChange }: {
  model: ProviderModelDraft;
  number: number;
  disabled: boolean;
  error?: string;
  onChange: (inputs: ProviderInputCapability[]) => void;
}) {
  const { t } = useTranslation("pages");
  const text = (key: string) => t(`configuredProviders.${key}`);
  const inputs: ProviderInputCapability[] = ["Text", "Image", "Audio", "Video"];
  const help = isMultimodalModel(model.modelType) ? "models.multimodalInputsHelp" : "models.mediaInputsHelp";

  return (
    <Field
      label={text("models.inputTypes")}
      hint={
        <div className="space-y-2">
          <p>{text("models.inputCapabilitiesHelp")}</p>
          <p>{text(help)}</p>
        </div>
      }
      hintAriaLabel={text("models.inputTypes")}
      error={error}
    >
      <div className="flex flex-wrap gap-2">
        {inputs.map((input) => {
          const checked = model.inputCapabilities.includes(input);
          const Icon = checked ? SquareCheck : Square;
          return (
            <Button
              key={input}
              type="button"
              size="sm"
              variant={checked ? "secondary" : "outline"}
              aria-pressed={checked}
              aria-label={t("configuredProviders.models.inputNumber", { number, input: text(`inputs.${input}`) })}
              disabled={disabled}
              className={cn(error && !checked && "border-[var(--color-error)]")}
              onClick={() => onChange(checked
                ? model.inputCapabilities.filter((value) => value !== input)
                : [...model.inputCapabilities, input])}
            >
              <Icon aria-hidden="true" className="size-4" />
              {text(`inputs.${input}`)}
            </Button>
          );
        })}
      </div>
    </Field>
  );
}

export interface ModelTestState {
  status: "testing" | "passed" | "failed";
  result?: ConfiguredModelTestResult;
  error?: string;
}

export function ConfiguredProviderModels({
  providerId,
  providerType,
  presetId,
  protocol,
  baseUrl,
  apiKey,
  headers,
  models,
  disabled,
  modelsRequiredError,
  modelErrors,
  focusRowId,
  focusNonce,
  onChange,
  testStates,
  onTestModel,
  onModelsImported,
}: {
  providerId?: string | null;
  providerType?: string | null;
  presetId?: string | null;
  protocol: ConfiguredProviderProtocol;
  baseUrl: string;
  apiKey: string;
  headers: ProviderHeaderDraft[];
  models: ProviderModelDraft[];
  disabled: boolean;
  modelsRequiredError?: string;
  modelErrors?: Record<string, ProviderModelFieldErrors>;
  focusRowId?: string | null;
  focusNonce?: number;
  onChange: (models: ProviderModelDraft[]) => void;
  testStates?: Record<string, ModelTestState>;
  onTestModel?: (model: ProviderModelDraft) => void;
  onModelsImported?: (count: number) => void;
}) {
  const { t } = useTranslation("pages");
  const editorPrefix = useId();
  const [editingRowId, setEditingRowId] = useState<string | null>(() => models.find(model => !model.modelId.trim())?.rowId ?? null);
  const [fetchDialogOpen, setFetchDialogOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const text = (key: string) => t(`configuredProviders.${key}`);
  const effortLabel = (value: ReasoningEffort) => t(`common:reasoningEffort.values.${value}`);
  const fieldError = (key?: string) => (key ? text(`validation.${key}`) : undefined);

  useEffect(() => {
    if (focusRowId) {
      setEditingRowId(focusRowId);
    }
  }, [focusRowId, focusNonce]);

  const update = (rowId: string, patch: Partial<ProviderModelDraft>) =>
    onChange(models.map((model) => model.rowId === rowId ? { ...model, ...patch } : model));
  const updateModel = (model: ProviderModelDraft, patch: Partial<ProviderModelDraft>) =>
    update(model.rowId, reconcileResponseSteer(protocol, { ...model, ...patch }));

  const reasoningChatCount = useMemo(
    () => models.filter((model) => model.modelType === "Text" && model.reasoning).length,
    [models],
  );

  function applyReasoningToAll(source: ProviderModelDraft) {
    const efforts = normalizeReasoningEfforts(source.supportedReasoningEfforts);
    const defaultEffort = source.defaultReasoningEffort && efforts.includes(source.defaultReasoningEffort)
      ? source.defaultReasoningEffort
      : null;
    onChange(models.map((model) => (
      model.modelType === "Text" && model.reasoning && model.rowId !== source.rowId
        ? { ...model, supportedReasoningEfforts: [...efforts], defaultReasoningEffort: defaultEffort }
        : model
    )));
  }

  function handleConfirmImport(imported: ProviderModelDraft[]) {
    if (!imported.length) return;
    onChange([...models, ...imported]);
    if (imported.length === 1 && !imported[0].contextWindowTokens.trim() && !isMediaModel(imported[0].modelType)) {
      setEditingRowId(imported[0].rowId);
    }
    onModelsImported?.(imported.length);
  }

  const showSearch = models.length > 6;
  const visibleModels = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return models;
    return models.filter((model) => {
      if (modelErrors?.[model.rowId]) return true;
      return `${model.modelId} ${model.name}`.toLowerCase().includes(query);
    });
  }, [modelErrors, models, searchQuery]);

  return (
    <section className="space-y-4 border-t border-[var(--color-outline-variant)] pt-6" aria-labelledby="provider-models-heading">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <h2 id="provider-models-heading" className="text-base font-semibold">{text("models.title")}</h2>
          {models.length > 0 && (
            <Badge variant="outline" className="tabular-nums text-xs">{models.length}</Badge>
          )}
          <InfoTooltip ariaLabel={text("models.title")}>{text("models.hint")}</InfoTooltip>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" variant="secondary" disabled={disabled} onClick={() => setFetchDialogOpen(true)}>
            <CloudDownload aria-hidden="true" className="size-4" />
            {text("discover.openButton")}
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={disabled}
            onClick={() => {
              const model = emptyProviderModel();
              setEditingRowId(model.rowId);
              onChange([...models, model]);
            }}
          >
            <Plus aria-hidden="true" className="size-4" />
            {text("models.add")}
          </Button>
        </div>
      </div>

      {showSearch && (
        <div className="relative max-w-sm">
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-[var(--color-on-surface-variant)]"
          />
          <TextInput
            aria-label={text("models.searchPlaceholder")}
            placeholder={text("models.searchPlaceholder")}
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.currentTarget.value)}
            className="pl-8"
          />
        </div>
      )}

      {models.length === 0 ? (
        <div className={cn(
          "flex flex-wrap items-center justify-center gap-3 rounded-lg border border-dashed py-8",
          modelsRequiredError ? "border-[var(--color-error)]" : "border-[var(--color-outline-variant)]",
        )}>
          <Button type="button" variant="secondary" size="sm" disabled={disabled} onClick={() => setFetchDialogOpen(true)}>
            <CloudDownload aria-hidden="true" className="size-4" />
            {text("discover.openButton")}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={disabled}
            onClick={() => {
              const model = emptyProviderModel();
              setEditingRowId(model.rowId);
              onChange([...models, model]);
            }}
          >
            <Plus aria-hidden="true" className="size-4" />
            {text("models.add")}
          </Button>
        </div>
      ) : (
        <div className="divide-y divide-[var(--color-outline-variant)] rounded-lg border border-[var(--color-outline-variant)]">
          {visibleModels.map((model) => {
            const index = models.findIndex((entry) => entry.rowId === model.rowId);
            const rowErrors = modelErrors?.[model.rowId];
            const hasRowError = Boolean(rowErrors && Object.keys(rowErrors).length > 0);
            const testState = testStates?.[model.rowId];
            const isTesting = testState?.status === "testing";
            const canTest = Boolean(onTestModel) && Boolean(model.modelId.trim()) && !isMediaModel(model.modelType);
            const contextLabel = !isMediaModel(model.modelType) ? formatContextTokens(model.contextWindowTokens) : null;
            const displayName = model.name.trim();
            const modelId = model.modelId.trim();
            const primaryLabel = displayName || modelId || text("models.new");
            const showSubId = Boolean(displayName && modelId && displayName !== modelId);
            const isExpanded = editingRowId === model.rowId;
            const isEmbedding = model.modelType === "TextEmbedding" || model.modelType === "MultimodalEmbedding";
            const isAuxiliary = isEmbedding || model.modelType === "TextRerank" || model.modelType === "MultimodalRerank";
            const hasAdvancedValue = Boolean(
              model.maxOutputTokens.trim()
              || model.supportsDeveloperRole
              || model.supportsResponseSteer
              || (model.logicalModelCode?.trim())
              || rowErrors?.maxOutputTokens
              || rowErrors?.logicalModelCode,
            );
            const showAdvanced = (model.modelType === "Text") || isAuxiliary;
            const reasoningSummary = model.modelType === "Text" && model.reasoning
              ? model.supportedReasoningEfforts.length > 0
                ? `${text("models.reasoningBadge")} · ${model.supportedReasoningEfforts.map(effortLabel).join("/")}`
                : text("models.reasoningBadge")
              : null;

            return (
              <div
                key={model.rowId}
                className={cn(
                  "min-w-0 px-4 py-3 transition-colors",
                  hasRowError && "bg-[var(--color-error)]/5",
                )}
              >
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                  <Switch
                    checked={model.enabled}
                    disabled={disabled}
                    aria-label={t("configuredProviders.models.enabledNumber", { number: index + 1 })}
                    onCheckedChange={(enabled) => update(model.rowId, { enabled })}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={cn(
                          "truncate text-sm font-medium",
                          hasRowError ? "text-[var(--color-error)]" : "text-[var(--color-on-surface)]",
                          !model.enabled && "opacity-60",
                        )}
                        title={primaryLabel}
                      >
                        {primaryLabel}
                      </span>
                      {showSubId && (
                        <span className="truncate font-mono text-xs text-[var(--color-on-surface-variant)]" title={modelId}>
                          {modelId}
                        </span>
                      )}
                    </div>
                  </div>
                  <div className="hidden flex-wrap items-center gap-1.5 sm:flex">
                    <Badge variant="outline" className="text-[11px]">{text(`modelTypes.${model.modelType}`)}</Badge>
                    {contextLabel && <Badge variant="outline" className="font-mono text-[11px]">{contextLabel}</Badge>}
                    {model.modelType === "Text" && model.inputCapabilities.includes("Image") && (
                      <Badge variant="secondary" className="text-[11px]">{text("inputs.Image")}</Badge>
                    )}
                    {reasoningSummary && (
                      <Badge variant="secondary" className="max-w-[14rem] truncate text-[11px]" title={reasoningSummary}>
                        {reasoningSummary}
                      </Badge>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {onTestModel && (
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={disabled || isTesting || !canTest}
                        title={isMediaModel(model.modelType) ? text("models.testUnsupported") : undefined}
                        aria-label={t("configuredProviders.models.testNumber", { number: index + 1 })}
                        onClick={() => onTestModel(model)}
                      >
                        {isTesting ? <><Spinner size={12} />{text("actions.testing")}</> : text("actions.test")}
                      </Button>
                    )}
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={disabled}
                      aria-label={t("configuredProviders.models.editNumber", { number: index + 1 })}
                      aria-expanded={isExpanded}
                      aria-controls={`${editorPrefix}-${model.rowId}`}
                      onClick={() => setEditingRowId(current => current === model.rowId ? null : model.rowId)}
                    >
                      {text(isExpanded ? "actions.collapse" : "actions.edit")}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={disabled}
                      aria-label={t("configuredProviders.models.removeNumber", { number: index + 1 })}
                      onClick={() => onChange(models.filter((entry) => entry.rowId !== model.rowId))}
                    >
                      {text("actions.remove")}
                    </Button>
                  </div>
                </div>

                {testState && testState.status !== "testing" && (
                  <div
                    role={testState.status === "failed" ? "alert" : "status"}
                    className={cn(
                      "mt-2 flex items-start gap-1.5 text-xs",
                      testState.status === "passed" ? "text-[var(--color-success,#16a34a)]" : "text-[var(--color-error)]",
                    )}
                  >
                    {testState.status === "passed"
                      ? <CheckCircle2 aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />
                      : <AlertCircle aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />}
                    <span className="min-w-0 break-words">
                      {testState.result?.message ?? testState.error}
                      {testState.result ? ` (${testState.result.latencyMs} ms)` : ""}
                      {testState.result?.outputPreview ? `: ${testState.result.outputPreview}` : ""}
                    </span>
                  </div>
                )}

                {isExpanded && (
                  <fieldset
                    id={`${editorPrefix}-${model.rowId}`}
                    disabled={disabled}
                    aria-label={t("configuredProviders.models.number", { number: index + 1 })}
                    className="mt-4 min-w-0 space-y-4 border-t border-[var(--color-outline-variant)] pt-4"
                  >
                    <div className="grid gap-4 md:grid-cols-2 md:[&_[data-slot=field]>div:first-child]:min-h-7">
                      <Field label={text("models.modelId")} required error={fieldError(rowErrors?.modelId)}>
                        <TextInput
                          aria-label={t("configuredProviders.models.idNumber", { number: index + 1 })}
                          aria-invalid={Boolean(rowErrors?.modelId)}
                          className={cn("font-mono", rowErrors?.modelId && invalidInputClass)}
                          value={model.modelId}
                          autoComplete="off"
                          spellCheck={false}
                          onChange={(event) => updateModel(model, { modelId: event.currentTarget.value })}
                        />
                      </Field>
                      <Field
                        label={text("models.name")}
                        hint={text("models.nameHint")}
                        hintAriaLabel={text("models.name")}
                        error={fieldError(rowErrors?.name)}
                      >
                        <TextInput
                          aria-label={t("configuredProviders.models.nameNumber", { number: index + 1 })}
                          aria-invalid={Boolean(rowErrors?.name)}
                          className={cn(rowErrors?.name && invalidInputClass)}
                          value={model.name}
                          placeholder={model.modelId.trim() || undefined}
                          onChange={(event) => update(model.rowId, { name: event.currentTarget.value })}
                        />
                      </Field>
                      <Field label={text("models.modelType")} required error={fieldError(rowErrors?.modelType)}>
                        <SelectInput
                          aria-label={t("configuredProviders.models.typeNumber", { number: index + 1 })}
                          aria-invalid={Boolean(rowErrors?.modelType) || undefined}
                          value={model.modelType}
                          disabled={disabled}
                          className={cn(rowErrors?.modelType && invalidInputClass)}
                          onValueChange={(value) => {
                            if (!value) return;
                            const modelType = value as ConfiguredProviderModelType;
                            updateModel(model, modelType === "Text" ? { modelType, inputCapabilities: ["Text"] } : {
                              modelType,
                              reasoning: false,
                              supportedReasoningEfforts: [],
                              defaultReasoningEffort: null,
                              supportsDeveloperRole: false,
                              supportsResponseSteer: false,
                              inputCapabilities: isMultimodalModel(modelType)
                                ? ["Text", "Image"]
                                : modelType === "SpeechRecognition"
                                  ? ["Audio"]
                                  : modelType === "RealtimeSpeech"
                                    ? ["Text", "Audio"]
                                    : ["Text"],
                              maxOutputTokens: "",
                              contextWindowTokens: "",
                            });
                          }}
                        >
                          {configuredProviderModelTypes.map((type) => (
                            <SelectItem key={type} value={type} disabled={!supportsModelType(type, protocol)}>
                              {text(`modelTypes.${type}`)}
                            </SelectItem>
                          ))}
                        </SelectInput>
                      </Field>
                      {!isMediaModel(model.modelType) && (
                        <Field
                          label={text("models.contextWindowTokens")}
                          required
                          error={fieldError(rowErrors?.contextWindowTokens)}
                        >
                          <ContextWindowInput
                            label={t("configuredProviders.models.contextNumber", { number: index + 1 })}
                            value={model.contextWindowTokens}
                            disabled={disabled}
                            invalid={Boolean(rowErrors?.contextWindowTokens)}
                            onChange={(contextWindowTokens) => update(model.rowId, { contextWindowTokens })}
                          />
                        </Field>
                      )}
                      {isEmbedding && (
                        <Field label={text("models.dimension")} required error={fieldError(rowErrors?.dimension)}>
                          <TextInput
                            type="text"
                            inputMode="numeric"
                            pattern="[0-9]*"
                            aria-invalid={Boolean(rowErrors?.dimension)}
                            className={cn(rowErrors?.dimension && invalidInputClass)}
                            value={model.dimension}
                            onChange={(event) => {
                              if (/^\d*$/.test(event.currentTarget.value)) update(model.rowId, { dimension: event.currentTarget.value });
                            }}
                          />
                        </Field>
                      )}
                      {model.modelType === "Text" && (
                        <div className="flex items-center gap-1.5 md:col-span-2">
                          <ToggleSwitch
                            label={text("models.imageInput")}
                            ariaLabel={t("configuredProviders.models.inputNumber", { number: index + 1, input: text("inputs.Image") })}
                            checked={model.inputCapabilities.includes("Image")}
                            disabled={disabled}
                            onCheckedChange={(checked) => update(model.rowId, {
                              inputCapabilities: checked ? ["Text", "Image"] : ["Text"],
                            })}
                          />
                          <InfoTooltip ariaLabel={text("models.imageInput")}>{text("models.chatInputsHelp")}</InfoTooltip>
                        </div>
                      )}
                    </div>

                    {model.modelType === "Text" && (
                      <ReasoningEffortEditor
                        modelNumber={index + 1}
                        reasoning={model.reasoning}
                        supportedReasoningEfforts={model.supportedReasoningEfforts}
                        defaultReasoningEffort={model.defaultReasoningEffort}
                        error={fieldError(rowErrors?.reasoningEfforts)}
                        disabled={disabled}
                        canApplyToAll={reasoningChatCount > 1}
                        onChange={(patch) => update(model.rowId, patch)}
                        onApplyToAll={() => applyReasoningToAll(model)}
                      />
                    )}

                    {(isMediaModel(model.modelType) || isMultimodalModel(model.modelType)) && (
                      <MultiInputCapabilities
                        model={model}
                        number={index + 1}
                        disabled={disabled}
                        error={fieldError(rowErrors?.inputCapabilities)}
                        onChange={(inputCapabilities) => update(model.rowId, { inputCapabilities })}
                      />
                    )}

                    {showAdvanced && (
                      <details
                        open={hasAdvancedValue || undefined}
                        className="rounded-lg border border-[var(--color-outline-variant)]/80 px-4 py-3"
                      >
                        <summary className={cn(
                          "cursor-pointer text-sm font-medium",
                          (rowErrors?.maxOutputTokens || rowErrors?.logicalModelCode) && "text-[var(--color-error)]",
                        )}>
                          {text("models.advanced")}
                        </summary>
                        <div className="mt-4 grid gap-4 md:grid-cols-2 md:[&_[data-slot=field]>div:first-child]:min-h-7">
                          {model.modelType === "Text" && (
                            <Field
                              label={text("models.maxOutputTokens")}
                              error={fieldError(rowErrors?.maxOutputTokens)}
                            >
                              <TextInput
                                aria-label={t("configuredProviders.models.outputNumber", { number: index + 1 })}
                                aria-invalid={Boolean(rowErrors?.maxOutputTokens)}
                                className={cn(rowErrors?.maxOutputTokens && invalidInputClass)}
                                type="text"
                                inputMode="numeric"
                                pattern="[0-9]*"
                                value={model.maxOutputTokens}
                                placeholder={text("models.unspecified")}
                                onChange={(event) => {
                                  if (/^\d*$/.test(event.currentTarget.value)) update(model.rowId, { maxOutputTokens: event.currentTarget.value });
                                }}
                              />
                            </Field>
                          )}
                          {isAuxiliary && (
                            <Field
                              label={text("models.logicalCode")}
                              hint={text("models.logicalCodeHelp")}
                              hintAriaLabel={text("models.logicalCode")}
                              error={fieldError(rowErrors?.logicalModelCode)}
                            >
                              <TextInput
                                aria-label={text("models.logicalCode")}
                                aria-invalid={Boolean(rowErrors?.logicalModelCode)}
                                className={cn(rowErrors?.logicalModelCode && invalidInputClass)}
                                value={model.logicalModelCode ?? ""}
                                autoComplete="off"
                                spellCheck={false}
                                onChange={(event) => update(model.rowId, { logicalModelCode: event.currentTarget.value })}
                              />
                            </Field>
                          )}
                          {protocol === "OpenAiChatCompletions" && model.modelType === "Text" && (
                            <div className="flex items-end pb-1.5">
                              <ToggleSwitch
                                label={text("models.developerRole")}
                                ariaLabel={t("configuredProviders.models.developerNumber", { number: index + 1 })}
                                checked={model.supportsDeveloperRole}
                                disabled={disabled}
                                onCheckedChange={(supportsDeveloperRole) => update(model.rowId, { supportsDeveloperRole })}
                              />
                            </div>
                          )}
                          {protocol === "OpenAiResponses" && model.modelType === "Text" && (
                            <div className="flex items-end gap-1 pb-1.5">
                              <ToggleSwitch
                                label={text("models.responseSteer")}
                                ariaLabel={t("configuredProviders.models.responseSteerNumber", { number: index + 1 })}
                                checked={model.supportsResponseSteer}
                                disabled={disabled}
                                onCheckedChange={(supportsResponseSteer) => updateModel(model, { supportsResponseSteer, supportsResponseSteerManual: true })}
                              />
                              <InfoTooltip ariaLabel={text("models.responseSteer")}>{text("models.responseSteerHint")}</InfoTooltip>
                            </div>
                          )}
                        </div>
                      </details>
                    )}
                  </fieldset>
                )}
              </div>
            );
          })}
        </div>
      )}

      {modelsRequiredError && (
        <p role="alert" className="text-xs text-[var(--color-error)]">{modelsRequiredError}</p>
      )}

      <FetchProviderModelsDialog
        open={fetchDialogOpen}
        onOpenChange={setFetchDialogOpen}
        providerId={providerId}
        providerType={providerType}
        presetId={presetId}
        protocol={protocol}
        baseUrl={baseUrl}
        apiKey={apiKey}
        headers={headers}
        existingModels={models}
        onConfirmAdd={handleConfirmImport}
      />
    </section>
  );
}
