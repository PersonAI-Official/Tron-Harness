import type {
  ConfiguredProvider,
  ConfiguredProviderCreate,
  ConfiguredProviderModel,
  ConfiguredProviderModelType,
  ConfiguredProviderProtocol,
  DiscoveredProviderModel,
  ProviderInputCapability,
  ProviderPreset,
  ProviderPresetModel,
} from "@/domain/model/api/configuredProviderApi";
import { normalizeReasoningEfforts } from "@/domain/model/constants/modelPageOptions";
import type { ReasoningEffort } from "@/domain/model/model";

export const configuredProviderProtocols: ConfiguredProviderProtocol[] = [
  "OpenAiChatCompletions", "OpenAiResponses", "GoogleGemini",
];

export const configuredProviderModelTypes: ConfiguredProviderModelType[] = [
  "Text", "TextEmbedding", "MultimodalEmbedding", "TextRerank", "MultimodalRerank", "Image", "Video", "SpeechSynthesis", "SpeechRecognition", "RealtimeSpeech",
];
export function isMultimodalModel(type: ConfiguredProviderModelType) { return type === "MultimodalEmbedding" || type === "MultimodalRerank"; }
export function isMediaModel(type: ConfiguredProviderModelType) {
  return !["Text", "TextEmbedding", "MultimodalEmbedding", "TextRerank", "MultimodalRerank"].includes(type);
}
export function supportsModelType(type: ConfiguredProviderModelType, protocol: ConfiguredProviderProtocol) {
  if (type === "Text") return true;
  if (isMediaModel(type)) return true;
  return ["OpenAiChatCompletions", "OpenAiResponses"].includes(protocol);
}

export function isOpenAiGpt6OrNewer(modelId: string): boolean {
  const normalized = modelId.trim().toLowerCase();
  const bare = normalized.startsWith("openai/") ? normalized.slice("openai/".length) : normalized;
  if (!bare.startsWith("gpt-")) return false;
  const rest = bare.slice("gpt-".length);
  const digits = /^[0-9]*/.exec(rest)?.[0] ?? "";
  if (!digits) return false;
  const next = rest.charAt(digits.length);
  const validBoundary = next === "" || next === "." || next === "-" || next === "_";
  const major = Number(digits);
  return validBoundary && Number.isInteger(major) && major >= 6 && major <= 4_294_967_295;
}

export function defaultSupportsResponseSteer(protocol: ConfiguredProviderProtocol, modelType: ConfiguredProviderModelType, modelId: string): boolean {
  if (protocol !== "OpenAiResponses" || modelType !== "Text") return false;
  return isOpenAiGpt6OrNewer(modelId);
}

export function reconcileResponseSteer(protocol: ConfiguredProviderProtocol, model: ProviderModelDraft): ProviderModelDraft {
  if (protocol !== "OpenAiResponses" || model.modelType !== "Text") {
    return model.supportsResponseSteer ? { ...model, supportsResponseSteer: false } : model;
  }
  if (model.supportsResponseSteerManual) return model;
  return { ...model, supportsResponseSteer: defaultSupportsResponseSteer(protocol, model.modelType, model.modelId) };
}

export interface ProviderModelDraft extends Omit<ConfiguredProviderModel, "contextWindowTokens" | "maxOutputTokens" | "dimension" | "supportsResponseSteer"> {
  rowId: string;
  dimension: string;
  contextWindowTokens: string;
  maxOutputTokens: string;
  supportsResponseSteer: boolean;
  supportsResponseSteerManual?: boolean;
}

export interface ProviderHeaderDraft { rowId: string; name: string; value: string }

export interface ConfiguredProviderDraft {
  providerType: string | null;
  displayName: string;
  protocol: ConfiguredProviderProtocol;
  baseUrl: string;
  apiKey: string;
  hasApiKey: boolean;
  apiKeySummary: string | null;
  enabled: boolean;
  defaultReasoningEfforts: ReasoningEffort[];
  maxRequestMb: string;
  headers: ProviderHeaderDraft[];
  models: ProviderModelDraft[];
}

export type ProviderDraftError =
  | "logicalModelCode"
  | "displayName"
  | "baseUrl"
  | "maxRequestMb"
  | "modelsRequired"
  | "modelId"
  | "modelName"
  | "duplicateModel"
  | "contextRequired"
  | "tokenLimit"
  | "outputLimit"
  | "headers"
  | "inputCapabilities"
  | "modelType"
  | "dimension"
  | "reasoningEfforts";

export type ProviderModelFieldName =
  | "modelType"
  | "modelId"
  | "name"
  | "contextWindowTokens"
  | "maxOutputTokens"
  | "dimension"
  | "logicalModelCode"
  | "inputCapabilities"
  | "reasoningEfforts";

export type ProviderModelFieldErrors = Partial<Record<ProviderModelFieldName, ProviderDraftError>>;

export interface ProviderValidationErrors {
  displayName?: ProviderDraftError;
  baseUrl?: ProviderDraftError;
  maxRequestMb?: ProviderDraftError;
  headers?: Record<string, ProviderDraftError>;
  modelsRequired?: ProviderDraftError;
  models: Record<string, ProviderModelFieldErrors>;
  firstError?: ProviderDraftError;
  firstInvalidRowId?: string;
}

export function hasValidationErrors(errors: ProviderValidationErrors): boolean {
  return Boolean(errors.firstError);
}

let draftSequence = 0;
export function draftRowId() { return `provider-draft-${++draftSequence}`; }

export function emptyProviderModel(): ProviderModelDraft {
  return {
    rowId: draftRowId(), logicalModelCode: null, dimension: "", modelType: "Text", modelCode: null, modelId: "", name: "", contextWindowTokens: "",
    maxOutputTokens: "", reasoning: false, supportedReasoningEfforts: [], defaultReasoningEffort: null, supportsDeveloperRole: false, supportsResponseSteer: false, supportsResponseSteerManual: false,
    inputCapabilities: ["Text"], enabled: true,
  };
}

export function emptyProviderDraft(): ConfiguredProviderDraft {
  return {
    providerType: "custom", displayName: "", protocol: "OpenAiChatCompletions", baseUrl: "",
    apiKey: "", hasApiKey: false, apiKeySummary: null, enabled: true, defaultReasoningEfforts: [], maxRequestMb: "", headers: [], models: [],
  };
}

export function configuredProviderToDraft(record: ConfiguredProvider): ConfiguredProviderDraft {
  const { providerId: _providerId, maxRequestBytes, ...connection } = record;
  const legacyEfforts = normalizeReasoningEfforts(record.defaultReasoningEfforts ?? []);
  return {
    ...connection,
    providerType: record.providerType ?? null,
    apiKey: "",
    // Migrate legacy provider-level defaults onto reasoning chat models that do not declare their own.
    defaultReasoningEfforts: [],
    maxRequestMb: maxRequestBytes ? String(Math.round(maxRequestBytes / (1024 * 1024))) : "",
    headers: Object.entries(record.requestHeaders).map(([name, value]) => ({ rowId: draftRowId(), name, value })),
    models: record.models.map((model) => {
      const modelType = model.modelType ?? "Text";
      const ownEfforts = normalizeReasoningEfforts(model.supportedReasoningEfforts ?? []);
      const migratedEfforts = modelType === "Text" && model.reasoning && ownEfforts.length === 0
        ? legacyEfforts
        : ownEfforts;
      const defaultEffort = model.defaultReasoningEffort && migratedEfforts.includes(model.defaultReasoningEffort)
        ? model.defaultReasoningEffort
        : null;
      return {
        ...model,
        dimension: model.dimension?.toString() ?? "",
        modelType,
        rowId: draftRowId(),
        contextWindowTokens: model.contextWindowTokens?.toString() ?? "",
        maxOutputTokens: model.maxOutputTokens?.toString() ?? "",
        supportedReasoningEfforts: migratedEfforts,
        defaultReasoningEffort: defaultEffort,
        supportsResponseSteer: model.supportsResponseSteer ?? defaultSupportsResponseSteer(record.protocol, modelType, model.modelId),
        supportsResponseSteerManual: true,
      };
    }),
  };
}

export function duplicateProviderDraft(record: ConfiguredProvider): ConfiguredProviderDraft {
  const draft = configuredProviderToDraft(record);
  return {
    ...draft, apiKey: "", hasApiKey: false, apiKeySummary: null,
    models: draft.models.map(model => ({
      ...model, modelCode: null,
      supportsResponseSteerManual: model.supportsResponseSteer !== defaultSupportsResponseSteer(record.protocol, model.modelType, model.modelId),
    })),
  };
}

export function presetToDraft(preset: ProviderPreset): ConfiguredProviderDraft | null {
  if (!preset.supported || !preset.protocol) return null;
  return {
    ...emptyProviderDraft(),
    providerType: preset.id, displayName: preset.name, protocol: preset.protocol, baseUrl: preset.baseUrl ?? "", models: [],
  };
}

export function presetModelToDraft(model: ProviderPresetModel, protocol: ConfiguredProviderProtocol): ProviderModelDraft {
  const allowed = ["text", "image"];
  const capabilityNames = { text: "Text", image: "Image", audio: "Audio", video: "Video" } as const;
  const inputs: ProviderInputCapability[] = model.inputCapabilities
    .filter((value) => allowed.includes(value)).map((value) => capabilityNames[value]);
  const draft: ProviderModelDraft = {
    ...emptyProviderModel(), modelId: model.modelId, name: model.name,
    contextWindowTokens: model.contextWindowTokens?.toString() ?? "", reasoning: model.reasoning,
    inputCapabilities: [...new Set<ProviderInputCapability>(["Text", ...inputs])],
  };
  return reconcileResponseSteer(protocol, draft);
}

export function discoveredModelToDraft(model: DiscoveredProviderModel, protocol: ConfiguredProviderProtocol): ProviderModelDraft {
  const isText = model.modelType === "Text";
  const draft: ProviderModelDraft = {
    ...emptyProviderModel(),
    modelType: model.modelType,
    modelId: model.modelId,
    name: model.name || model.modelId,
    contextWindowTokens: model.contextWindowTokens?.toString() ?? "",
    maxOutputTokens: isText && model.maxOutputTokens ? model.maxOutputTokens.toString() : "",
    reasoning: isText ? model.reasoning : false,
    inputCapabilities: model.inputCapabilities.length > 0 ? [...new Set(model.inputCapabilities)] : ["Text"],
  };
  return reconcileResponseSteer(protocol, draft);
}

export function formatContextTokens(value: string | number | null | undefined): string | null {
  const num = typeof value === "number" ? value : (value && /^\d+$/.test(value.trim()) ? Number(value.trim()) : null);
  if (!num || !Number.isFinite(num) || num <= 0) return null;
  if (num >= 1_000_000) {
    const m = num / 1_000_000;
    return `${Number.isInteger(m) ? m : Number(m.toFixed(1))}M`;
  }
  if (num >= 1_000) {
    const k = num / 1_000;
    return `${Number.isInteger(k) ? k : Number(k.toFixed(0))}K`;
  }
  return String(num);
}

const forbiddenHeaders = new Set([
  "authorization", "proxy-authorization", "x-api-key", "api-key", "x-goog-api-key", "cookie", "set-cookie",
  "host", "content-length", "connection", "transfer-encoding", "upgrade", "trailer", "te",
]);

function tokenLimit(value: string): number | null {
  return value.trim() === "" ? null : Number(value);
}

export function validateProviderDraftFields(draft: ConfiguredProviderDraft): ProviderValidationErrors {
  const errors: ProviderValidationErrors = { models: {} };
  const recordFirst = (err: ProviderDraftError, rowId?: string) => {
    if (!errors.firstError) errors.firstError = err;
    if (rowId && !errors.firstInvalidRowId) errors.firstInvalidRowId = rowId;
  };

  if (!draft.displayName.trim()) {
    errors.displayName = "displayName";
    recordFirst("displayName");
  }
  try {
    const url = new URL(draft.baseUrl.trim());
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
      errors.baseUrl = "baseUrl";
      recordFirst("baseUrl");
    }
  } catch {
    errors.baseUrl = "baseUrl";
    recordFirst("baseUrl");
  }
  if (draft.maxRequestMb.trim() !== "") {
    const mb = Number(draft.maxRequestMb.trim());
    if (!Number.isSafeInteger(mb) || mb < 1 || mb > 256) {
      errors.maxRequestMb = "maxRequestMb";
      recordFirst("maxRequestMb");
    }
  }

  const headerNames = new Set<string>();
  const headerErrors: Record<string, ProviderDraftError> = {};
  for (const header of draft.headers) {
    const name = header.name.trim().toLowerCase();
    if (!/^[!#$%&'*+.^_`|~0-9a-z-]+$/.test(name) || forbiddenHeaders.has(name) || headerNames.has(name) || /[\r\n\0]/.test(header.value)) {
      headerErrors[header.rowId] = "headers";
      recordFirst("headers");
    }
    headerNames.add(name);
  }
  if (Object.keys(headerErrors).length > 0) errors.headers = headerErrors;

  if (!draft.models.length) {
    errors.modelsRequired = "modelsRequired";
    recordFirst("modelsRequired");
    return errors;
  }

  const seenIds = new Map<string, string>();
  for (const model of draft.models) {
    const rowErrors: ProviderModelFieldErrors = {};
    const setRowError = (field: ProviderModelFieldName, err: ProviderDraftError) => {
      if (!rowErrors[field]) rowErrors[field] = err;
      recordFirst(err, model.rowId);
    };

    const logicalCode = model.logicalModelCode?.trim();
    if (logicalCode && (logicalCode.length > 256 || /[\u0000-\u001f]/.test(logicalCode) || /^(MODEL-|AUTO:|PERSON_AI:)/.test(logicalCode))) {
      setRowError("logicalModelCode", "logicalModelCode");
    }
    if (!supportsModelType(model.modelType, draft.protocol)) {
      setRowError("modelType", "modelType");
    }
    if (["TextEmbedding", "MultimodalEmbedding"].includes(model.modelType)
      && (!/^\d+$/.test(model.dimension) || !Number.isSafeInteger(Number(model.dimension)) || Number(model.dimension) < 1 || Number(model.dimension) > 4294967295)) {
      setRowError("dimension", "dimension");
    }
    const trimmedId = model.modelId.trim();
    if (!trimmedId) {
      setRowError("modelId", "modelId");
    } else if (seenIds.has(trimmedId)) {
      setRowError("modelId", "duplicateModel");
      const firstRowId = seenIds.get(trimmedId)!;
      errors.models[firstRowId] = { ...errors.models[firstRowId], modelId: "duplicateModel" };
    } else {
      seenIds.set(trimmedId, model.rowId);
    }

    const context = tokenLimit(model.contextWindowTokens);
    const output = tokenLimit(model.maxOutputTokens);
    if (!isMediaModel(model.modelType) && context === null) {
      setRowError("contextWindowTokens", "contextRequired");
    } else if (context !== null && (!Number.isSafeInteger(context) || context <= 0 || context > 4_294_967_295)) {
      setRowError("contextWindowTokens", "tokenLimit");
    }
    if (output !== null && (!Number.isSafeInteger(output) || output <= 0 || output > 4_294_967_295)) {
      setRowError("maxOutputTokens", "tokenLimit");
    } else if (context !== null && output !== null && Number.isSafeInteger(context) && output > context) {
      setRowError("maxOutputTokens", "outputLimit");
    }

    if (["TextEmbedding", "TextRerank"].includes(model.modelType) && (model.inputCapabilities.length !== 1 || model.inputCapabilities[0] !== "Text")) {
      setRowError("inputCapabilities", "inputCapabilities");
    } else if (isMultimodalModel(model.modelType) && !model.inputCapabilities.some(value => value !== "Text")) {
      setRowError("inputCapabilities", "inputCapabilities");
    } else if (!model.inputCapabilities.length || (!isMediaModel(model.modelType) && !isMultimodalModel(model.modelType) && (!model.inputCapabilities.includes("Text") || model.inputCapabilities.some((value) => value === "Audio" || value === "Video")))) {
      setRowError("inputCapabilities", "inputCapabilities");
    }

    if (model.modelType !== "Text" || !model.reasoning) {
      if (model.supportedReasoningEfforts.length || model.defaultReasoningEffort) {
        setRowError("reasoningEfforts", "reasoningEfforts");
      }
    } else if (model.defaultReasoningEffort && !model.supportedReasoningEfforts.includes(model.defaultReasoningEffort)) {
      setRowError("reasoningEfforts", "reasoningEfforts");
    }

    if (Object.keys(rowErrors).length > 0) {
      errors.models[model.rowId] = rowErrors;
    }
  }

  return errors;
}

export function validateProviderDraft(draft: ConfiguredProviderDraft): ProviderDraftError | null {
  return validateProviderDraftFields(draft).firstError ?? null;
}

export function providerDraftToPayload(draft: ConfiguredProviderDraft): ConfiguredProviderCreate {
  return {
    providerType: draft.providerType,
    displayName: draft.displayName.trim(),
    protocol: draft.protocol,
    baseUrl: draft.baseUrl.trim(),
    apiKey: draft.apiKey.trim() || null,
    enabled: draft.enabled,
    requestHeaders: Object.fromEntries(draft.headers.map((header) => [header.name.trim(), header.value])),
    defaultReasoningEfforts: [],
    maxRequestBytes: draft.maxRequestMb.trim() === "" ? null : Number(draft.maxRequestMb.trim()) * 1024 * 1024,
    models: draft.models.map(({ rowId: _rowId, supportsResponseSteerManual: _supportsResponseSteerManual, dimension, contextWindowTokens, maxOutputTokens, ...model }) => {
      const supportedReasoningEfforts = model.modelType === "Text" && model.reasoning
        ? normalizeReasoningEfforts(model.supportedReasoningEfforts)
        : [];
      const modelId = model.modelId.trim();
      return {
        dimension: ["TextEmbedding", "MultimodalEmbedding"].includes(model.modelType) ? tokenLimit(dimension) : null,
        ...model,
        logicalModelCode: model.logicalModelCode?.trim() || null,
        modelId,
        name: model.name.trim() || modelId,
        supportsResponseSteer: draft.protocol === "OpenAiResponses" && model.modelType === "Text" ? model.supportsResponseSteer : false,
        supportedReasoningEfforts,
        defaultReasoningEffort: model.defaultReasoningEffort && supportedReasoningEfforts.includes(model.defaultReasoningEffort) ? model.defaultReasoningEffort : null,
        contextWindowTokens: tokenLimit(contextWindowTokens),
        maxOutputTokens: tokenLimit(maxOutputTokens),
      };
    }),
  };
}
