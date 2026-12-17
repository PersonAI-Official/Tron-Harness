import { requestApi } from "@/shared/api/httpClient";
import type { ModelReadinessSummary, ModelSelectOption } from "@/domain/model/model";
export const modelApiEndpoints = {
  getModelReadiness: "GET /api/v1/model-providers/readiness",
  listProviderModelSelectOptions: "GET /api/v1/model-providers/select-options",
} as const;
export function fetchModelReadiness(signal?: AbortSignal) {
  return requestApi<ModelReadinessSummary>(modelApiEndpoints.getModelReadiness, { signal });
}
export function fetchModelSelectOptions(workspaceCode = "", signal?: AbortSignal) {
  return requestApi<ModelSelectOption[]>(modelApiEndpoints.listProviderModelSelectOptions, {
    queryParams: { workspaceCode }, signal,
  });
}
