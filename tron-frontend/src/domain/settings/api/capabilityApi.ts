import { requestApi } from "@/shared/api/httpClient";

export interface CapabilityPackRecord {
  id: string;
  name: string;
  version: string;
  cuaDriverSdkVersion: string | null;
  description: string;
  readme: string | null;
  provider: string;
  updatedAt: string | null;
  effective: boolean;
  lastError: string | null;
  lifecycle: "system" | "builtin" | "external";
  canDisable: boolean;
  canUninstall: boolean;
  kind: "capability" | "plugin";
  configurable: boolean;
  contents: CapabilityContentRecord[];
}

export interface CapabilityContentRecord {
  displayName?: string;
  kind: string;
  name: string;
  description: string;
  provides?: string[];
}

export type ExtensionSelectionMode = "MultipleOptional" | "SingleRequired";

export type ExtensionImplementationStatus = "Effective" | "Disabled" | "PackDisabled" | "Required";

export interface ExtensionImplementationRecord {
  implementationId: string;
  extensionPoint: string;
  rawExtensionPoint: string;
  extensionName: string;
  implementation: string;
  description: string;
  providerPackId: string;
  providerPackName: string;
  provider: string;
  providerPackExists: boolean;
  providerPackConfigurable: boolean;
  selectionMode: ExtensionSelectionMode;
  status: ExtensionImplementationStatus;
  packEnabled: boolean;
  canToggle: boolean;
}

export interface PackConfigurationSnapshot {
  packId: string;
  configurable: boolean;
  schema: Record<string, unknown> | null;
  value: unknown;
  defaultValue: unknown;
  configuredSecretPaths: string[];
  effective: boolean;
  lastError: string | null;
}

export function listCapabilityPacks(signal?: AbortSignal) {
  return requestApi<CapabilityPackRecord[]>("GET /api/v1/capabilities/packs", {
    signal,
    queryParams: { includeContents: false },
  });
}

export async function getCapabilityPluginCounts(signal?: AbortSignal) {
  const packs = await requestApi<CapabilityPackRecord[]>("GET /api/v1/capabilities/packs", {
    signal,
    queryParams: { includeContents: true },
  });
  const plugins = new Set<string>();
  const enabled = new Set<string>();
  for (const pack of packs) {
    for (const item of pack.contents) {
      if (item.kind !== "Plugin") continue;
      plugins.add(item.name);
      if (pack.effective) enabled.add(item.name);
    }
  }
  return { total: plugins.size, enabled: enabled.size };
}

export async function getCapabilityPack(id: string, signal?: AbortSignal) {
  const records = await requestApi<CapabilityPackRecord[]>("GET /api/v1/capabilities/packs", {
    signal, queryParams: { id, includeContents: true },
  });
  return records.find(record => record.id === id);
}

export function listExtensionImplementations(signal?: AbortSignal) {
  return requestApi<ExtensionImplementationRecord[]>(
    "GET /api/v1/capabilities/extensions",
    { signal }
  );
}

export function setExtensionImplementationEnabled(extensionPoint: string, implementationId: string, enabled: boolean) {
  return requestApi<ExtensionImplementationRecord[]>(
    "PUT /api/v1/capabilities/extensions/{point}/implementations/{implementationId}/enabled",
    {
      pathParams: { point: extensionPoint, implementationId },
      body: { enabled },
    }
  );
}

export function getCapabilityPackConfiguration(packId: string, signal?: AbortSignal) {
  return requestApi<PackConfigurationSnapshot>(
    "GET /api/v1/capabilities/packs/{id}/configuration",
    { pathParams: { id: packId }, signal }
  );
}

export function updateCapabilityPackConfiguration(packId: string, value: unknown) {
  return requestApi<PackConfigurationSnapshot>(
    "PUT /api/v1/capabilities/packs/{id}/configuration",
    { pathParams: { id: packId }, body: { value } }
  );
}

export function resetCapabilityPackConfiguration(packId: string) {
  return requestApi<PackConfigurationSnapshot>(
    "DELETE /api/v1/capabilities/packs/{id}/configuration",
    { pathParams: { id: packId } }
  );
}

export async function importCapabilityPack(file: File) {
  const body = new FormData();
  body.append("file", file);
  const result = await requestApi<CapabilityPackRecord>(
    "POST /api/v1/capabilities/packs/import",
    { body }
  );
  window.dispatchEvent(new Event("tron:navigation-updated"));
  return result;
}
