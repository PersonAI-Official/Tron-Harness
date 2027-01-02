import { buildApiUrl, requestApi, requestApiBlob } from "@/shared/api/httpClient";
import type { Skin } from "./Skin";
import { subscribeSharedEvent } from "@/shared/api/sharedEventStream";

const base = "/api/v1/system/skins";
export const skinApi = {
  list: () => requestApi<Skin[]>(base),
  active: () => requestApi<{ skin: Skin }>(`${base}/active`),
  activate: (id: string) => requestApi<{ skin: Skin }>(`PUT ${base}/active`, { body: { id } }),
  install: (file: File) => requestApi<{ skin: Skin }>(`POST ${base}`, { body: file }),
  uninstall: (id: string) => requestApi<void>(`DELETE ${base}/${encodeURIComponent(id)}`),
  resource: async (id: string, path: string, revision?: string) => {
    const query = revision ? `?v=${encodeURIComponent(revision)}` : "";
    const result = await requestApiBlob(
      `${base}/${encodeURIComponent(id)}/resources/${path.split("/").map(encodeURIComponent).join("/")}${query}`,
      { cache: "no-cache", signal: AbortSignal.timeout(10000) },
    );
    return result.blob;
  },
  watch: (onChange: () => void) => {
    return subscribeSharedEvent(buildApiUrl(`${base}/events`), "skin-changed", onChange);
  },
};
