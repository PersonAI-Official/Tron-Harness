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
  /**
   * OAuth services declared by the pack. Always present on current backends
   * (empty when the pack declares none); optional so older backends still work.
   */
  oauth2Providers?: CapabilityOAuthProviderRecord[] | null;
  /** Number of enabled skills in this pack that no Agent is assigned to. */
  unassignedSkillCount?: number | null;
}

export interface CapabilityContentRecord {
  displayName?: string;
  kind: string;
  name: string;
  description: string;
  provides?: string[];
}

export interface CapabilityOAuthScopeRecord {
  id: string;
  name: string;
  description: string;
}

export interface CapabilityOAuthProviderRecord {
  id: string;
  accountKind: string;
  displayName: string;
  clientSecretRequired: boolean;
  defaultScopes: string[];
  scopes: CapabilityOAuthScopeRecord[];
}

/**
 * Normalize `oauth2Providers` from a pack record. The wire shape is fixed by
 * Contract C, but reading defensively keeps older/partial responses harmless.
 */
export function readOAuth2Providers(record: unknown): CapabilityOAuthProviderRecord[] {
  const raw = (record as { oauth2Providers?: unknown } | null | undefined)?.oauth2Providers;
  if (!Array.isArray(raw)) return [];
  const providers: CapabilityOAuthProviderRecord[] = [];
  for (const entry of raw) {
    if (!entry || typeof entry !== "object") continue;
    const value = entry as Record<string, unknown>;
    const id = typeof value.id === "string" ? value.id : "";
    const accountKind = typeof value.accountKind === "string" ? value.accountKind : "";
    if (!id && !accountKind) continue;
    const scopes: CapabilityOAuthScopeRecord[] = [];
    if (Array.isArray(value.scopes)) {
      for (const rawScope of value.scopes) {
        if (!rawScope || typeof rawScope !== "object") continue;
        const scope = rawScope as Record<string, unknown>;
        const scopeId = typeof scope.id === "string" ? scope.id : "";
        if (!scopeId) continue;
        scopes.push({
          id: scopeId,
          name: (typeof scope.name === "string" ? scope.name.trim() : "") || scopeId,
          description: typeof scope.description === "string" ? scope.description : "",
        });
      }
    }
    providers.push({
      id: id || accountKind,
      accountKind,
      displayName:
        (typeof value.displayName === "string" ? value.displayName.trim() : "") ||
        accountKind ||
        id,
      clientSecretRequired: value.clientSecretRequired === true,
      defaultScopes: Array.isArray(value.defaultScopes)
        ? value.defaultScopes.filter(
            (scope): scope is string => typeof scope === "string" && scope.length > 0
          )
        : [],
      scopes,
    });
  }
  return providers;
}

/** Read the non-negative unassigned skill count, treating absent values as zero. */
export function readUnassignedSkillCount(value: unknown): number {
  const count = (value as { unassignedSkillCount?: unknown } | null | undefined)?.unassignedSkillCount;
  return typeof count === "number" && Number.isFinite(count) && count > 0
    ? Math.floor(count)
    : 0;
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

export interface InstalledPackReadme {
  file: string;
  content: string;
}

export function getCapabilityPackReadme(
  packId: string,
  file: string,
  signal?: AbortSignal
) {
  return requestApi<InstalledPackReadme>(
    "GET /api/v1/capabilities/packs/{id}/readme",
    {
      pathParams: { id: packId },
      queryParams: { file },
      signal,
    }
  );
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

export interface ImportCapabilityPackResult {
  packId: string;
  version: string;
  enabled: boolean;
  itemId: string;
  status: "pending" | "succeeded" | "failed";
  error: string | null;
}

export async function importCapabilityPack(file: File) {
  const body = new FormData();
  body.append("file", file);
  const result = await requestApi<ImportCapabilityPackResult>(
    "POST /api/v1/capabilities/packs/import",
    { body }
  );
  if (result.status !== "pending") {
    window.dispatchEvent(new Event("tron:navigation-updated"));
  }
  return result;
}

/** Snapshot returned by GET/PUT `/api/v1/capabilities/packs/{id}/permissions`. */
export interface CapabilityPackPermissionsSnapshot {
  packId: string;
  declared: string[];
  grants: { permission: string; granted: boolean }[];
}

export function getCapabilityPackPermissions(packId: string, signal?: AbortSignal) {
  return requestApi<CapabilityPackPermissionsSnapshot>(
    "GET /api/v1/capabilities/packs/{id}/permissions",
    { pathParams: { id: packId }, signal }
  );
}

export function updateCapabilityPackPermissions(
  packId: string,
  grants: Record<string, boolean>,
) {
  return requestApi<CapabilityPackPermissionsSnapshot>(
    "PUT /api/v1/capabilities/packs/{id}/permissions",
    {
      pathParams: { id: packId },
      body: { grants },
      // Host UI operations must prove they did not originate from a capability
      // pack bridge request; the backend rejects permission writes without it.
      headers: { "X-Tron-Host-Operation": "capability-permissions" },
    }
  );
}
