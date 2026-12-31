import { isApiError, requestApi } from "@/shared/api/httpClient";

export type CenterStatus =
  | "all"
  | "installed"
  | "pending_config"
  | "updatable"
  | "enabled"
  | "disabled";

export type PlatformScope = "universal" | "platform_specific";

/** Runtime kind (`declarative` / `wasm` / `native`) declared by the pack manifest; older backends omit it. */
export type CapabilityRuntimeKind = "declarative" | "wasm" | "native";

export type PackLifecycle = "system" | "builtin" | "external";

export interface PlatformTarget {
  os: string;
  arch: string;
  platformKey: string;
}

export interface CenterQuery {
  current: number;
  size: number;
  keyword: string;
  category: string;
  source: string;
  status: CenterStatus;
}

export interface CenterPack {
  packId: string;
  releaseId: string | null;
  name: string;
  description: string;
  author: string;
  version: string;
  source: string;
  category: string | null;
  categories?: string[];
  installedVersion: string | null;
  enabled: boolean;
  lastError: string | null;
  builtin: boolean;
  lifecycle: PackLifecycle;
  canDisable: boolean;
  canUninstall: boolean;
  updateAvailable: boolean;
  updateCheckFailed: boolean;
  fileSize: number | null;
  downloads: number | null;
  stars: number | null;
  repoUrl: string | null;
  platformScope: PlatformScope;
  platforms: PlatformTarget[];
  /** `any` or `<os>-<arch>`, straight from the manifest. Optional on older backends. */
  platform?: string | null;
  /** `declarative` | `wasm` | `native`. Optional on older backends. */
  runtime?: CapabilityRuntimeKind | string | null;
  compatibleWithCurrentPlatform: boolean;
  /**
   * Enabled skills in this pack that no Agent is assigned to. Zero when the
   * pack is not enabled, has no skills, or the backend predates the field.
   */
  unassignedSkillCount?: number | null;
}

export interface CenterPage {
  current: number;
  size: number;
  total: number;
  records: CenterPack[];
  updateCheckIncomplete: boolean;
}

export type CenterDependencyStatus =
  | "installed"
  | "will_install"
  | "upgrade_required"
  | "missing";

/** A manifest dependency resolved against the registry and local installs. */
export interface ResolvedDependency {
  packId: string;
  name: string;
  requiredVersion: string;
  resolvedVersion: string | null;
  resolvedReleaseId: string | null;
  status: CenterDependencyStatus;
}

export interface CenterDetail {
  pack: CenterPack;
  manifest: {
    framework: string;
    permissions?: string[];
    dependencies?: { id: string; version: string }[];
    platform?: string;
    runtime?: string;
  };
  /** Absent on older backends; read through `readResolvedDependencies`. */
  resolvedDependencies?: ResolvedDependency[];
  readme: string | null;
  /** Raw source URL of the loaded README; optional on older backends. */
  readmeUrl?: string | null;
  releaseNotes: string | null;
  signingKeyId: string | null;
  sha256: string;
  installable: boolean;
  installBlockReason: string | null;
}

/** A queue item created by a center install, in topological order. */
export interface CenterEnqueuedPack {
  packId: string;
  packName: string;
  /** Queue snapshots stringify item ids, so accept either shape. */
  queueItemId: number | string;
}

export interface CenterInstallResult {
  packId: string;
  version: string;
  enabled: boolean;
  itemId?: string;
  status?: "pending" | "succeeded" | "failed";
  /** Absent on older backends; read through `readEnqueuedPacks`. */
  enqueued?: CenterEnqueuedPack[];
}

export type CapabilityPackDependencyStatus =
  | "installed"
  | "missing"
  | "incompatible";

export interface CapabilityPackDependency {
  packId: string;
  name: string;
  requiredVersion: string;
  installedVersion: string | null;
  status: CapabilityPackDependencyStatus;
}

export interface CapabilityPackDependent {
  packId: string;
  name: string;
  enabled: boolean;
}

export interface CapabilityExternalAccount {
  accountKind: string;
  required: boolean;
  scopes: string[];
}

/** Relation fields added to `CapabilityPackInfo`; all optional on the wire. */
export interface CapabilityPackRelations {
  dependencies?: CapabilityPackDependency[];
  dependents?: CapabilityPackDependent[];
  externalAccounts?: CapabilityExternalAccount[];
}

export function readResolvedDependencies(detail: unknown): ResolvedDependency[] {
  const list = (detail as CenterDetail | null | undefined)?.resolvedDependencies;
  return Array.isArray(list)
    ? list.filter(
        (item) => item != null && typeof item.packId === "string"
      )
    : [];
}

export function readEnqueuedPacks(result: unknown): CenterEnqueuedPack[] {
  const list = (result as CenterInstallResult | null | undefined)?.enqueued;
  return Array.isArray(list)
    ? list.filter(
        (item) =>
          item != null &&
          typeof item.packId === "string" &&
          item.queueItemId != null
      )
    : [];
}

export function readPackRelations(
  record: unknown
): Required<CapabilityPackRelations> {
  const relations = (record as CapabilityPackRelations | null | undefined) ?? {};
  const list = <T,>(value: T[] | undefined, valid: (item: T) => boolean): T[] =>
    Array.isArray(value) ? value.filter((item) => item != null && valid(item)) : [];
  return {
    dependencies: list(relations.dependencies, (item) => typeof item.packId === "string"),
    dependents: list(relations.dependents, (item) => typeof item.packId === "string"),
    externalAccounts: list(relations.externalAccounts, (item) => typeof item.accountKind === "string").map(
      (item) => ({
        ...item,
        required: item.required === true,
        scopes: Array.isArray(item.scopes) ? item.scopes : [],
      })
    ),
  };
}

export interface CenterVersions {
  current: number;
  size: number;
  total: number;
  records: { releaseId: string; version: string }[];
}

export interface CenterSettings {
  revision: string;
  registryUrl: string;
  mirrorBaseUrl: string;
  indexTtlSeconds: number;
  defaultRegistryUrl: string;
  registryUrlOverriddenByEnv: boolean;
  mirrorBaseUrlOverriddenByEnv: boolean;
}

export interface UpdateCenterSettingsPayload {
  revision?: string;
  registryUrl: string;
  mirrorBaseUrl: string;
  indexTtlSeconds: number;
}

export interface GithubReleaseAsset {
  releaseId: string;
  assetName: string;
  fileSize: number | null;
  recommended: boolean;
}

export interface GithubReleaseTag {
  tag: string;
  version: string;
  prerelease: boolean;
  publishedAt: string | null;
}

export interface GithubRepoInspection {
  repo: string;
  repoUrl: string;
  description: string | null;
  stars: number | null;
  selectedTag: string;
  tags: GithubReleaseTag[];
  assets: GithubReleaseAsset[];
}

export function isCenterReleaseUnavailable(error: unknown) {
  return isApiError(error) && error.code === "101038004";
}

export function getCenterPage(query: CenterQuery, signal?: AbortSignal) {
  return requestApi<CenterPage>("GET /api/v1/capabilities/center", {
    signal,
    queryParams: {
      ...query,
      keyword: query.keyword || undefined,
      category: query.category || undefined,
      source: query.source || undefined,
    },
  });
}

/** Load every center result matching the filters, across all result pages. */
export async function listCenterPacks(
  filters: Pick<CenterQuery, "keyword" | "category" | "source" | "status">,
  signal?: AbortSignal
) {
  const query: CenterQuery = {
    current: 1,
    size: 100,
    ...filters,
  };
  const first = await getCenterPage(query, signal);
  const records = [...first.records];
  const pageCount = Math.ceil(first.total / first.size);
  if (pageCount > 1) {
    const rest = await Promise.all(
      Array.from({ length: pageCount - 1 }, (_, index) =>
        getCenterPage({ ...query, current: index + 2 }, signal)
      )
    );
    for (const page of rest) records.push(...page.records);
  }
  return records;
}

/**
 * Load every installed pack that still has unassigned skills, across all
 * result pages. The batch assignment action applies to the whole view rather
 * than only the page currently visible.
 */
export function listPendingConfigPacks(signal?: AbortSignal) {
  return listCenterPacks(
    { keyword: "", category: "", source: "", status: "pending_config" },
    signal
  );
}

export function getCenterCategories(signal?: AbortSignal) {
  return requestApi<{ categories: string[] }>(
    "GET /api/v1/capabilities/center/categories",
    { signal }
  );
}

export function refreshCenterIndex() {
  return requestApi<{
    generatedAt: string | null;
    packCount: number;
    stale: boolean;
  }>("POST /api/v1/capabilities/center/refresh");
}

export function getCenterSettings(signal?: AbortSignal) {
  return requestApi<CenterSettings>(
    "GET /api/v1/capabilities/center/settings",
    { signal }
  );
}

export function updateCenterSettings(payload: UpdateCenterSettingsPayload) {
  return requestApi<{
    revision: string;
    registryUrl: string;
    mirrorBaseUrl: string;
    indexTtlSeconds: number;
  }>("PUT /api/v1/capabilities/center/settings", {
    body: payload,
  });
}

export function inspectGithubRepo(
  repo: string,
  tag?: string,
  signal?: AbortSignal
) {
  return requestApi<GithubRepoInspection>(
    "POST /api/v1/capabilities/center/github/inspect",
    {
      body: { repo, tag: tag || undefined },
      signal,
    }
  );
}

export function getCenterDetail(id: string, signal?: AbortSignal) {
  return requestApi<CenterDetail>(
    "GET /api/v1/capabilities/center/releases/{id}",
    { pathParams: { id }, signal }
  );
}

export interface CenterReleaseReadme {
  file: string;
  readmeUrl: string;
  content: string;
}

export function getCenterReleaseReadme(
  releaseId: string,
  file: string,
  signal?: AbortSignal
) {
  return requestApi<CenterReleaseReadme>(
    "GET /api/v1/capabilities/center/releases/{id}/readme",
    {
      pathParams: { id: releaseId },
      queryParams: { file },
      signal,
    }
  );
}

export function getCenterVersions(
  id: string,
  current: number,
  signal?: AbortSignal
) {
  return requestApi<CenterVersions>(
    "GET /api/v1/capabilities/center/packs/{id}/versions",
    { pathParams: { id }, queryParams: { current, size: 20 }, signal }
  );
}

export async function installCenterRelease(
  id: string,
  expectedInstalledVersion: string | null,
  expectedSha256: string
) {
  const result = await requestApi<CenterInstallResult>(
    "POST /api/v1/capabilities/center/releases/{id}/install",
    {
      pathParams: { id },
      body: { expectedInstalledVersion, expectedSha256 },
    }
  );
  if (result.status !== "pending") {
    window.dispatchEvent(new Event("tron:navigation-updated"));
  }
  return result;
}

export interface CenterBatchUpdateTarget {
  releaseId: string;
  expectedInstalledVersion: string | null;
  expectedSha256: string;
}

export interface CenterBatchInstallResult {
  status: "pending";
  enqueued: CenterEnqueuedPack[];
}

/**
 * Submit every reviewed update as one dependency-aware queue batch. The
 * backend resolves the merged graph and enqueues dependencies first.
 */
export function updateCenterReleases(targets: CenterBatchUpdateTarget[]) {
  return requestApi<CenterBatchInstallResult>(
    "POST /api/v1/capabilities/center/updates",
    { body: { targets } }
  );
}
