import { isApiError, requestApi } from "@/shared/api/httpClient";

export type CenterStatus =
  | "all"
  | "installed"
  | "updatable"
  | "enabled"
  | "disabled";

export type PlatformScope = "universal" | "platform_specific";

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
  installedVersion: string | null;
  enabled: boolean;
  lastError: string | null;
  builtin: boolean;
  updateAvailable: boolean;
  updateCheckFailed: boolean;
  fileSize: number | null;
  downloads: number | null;
  stars: number | null;
  repoUrl: string | null;
  platformScope: PlatformScope;
  platforms: PlatformTarget[];
  compatibleWithCurrentPlatform: boolean;
}

export interface CenterPage {
  current: number;
  size: number;
  total: number;
  records: CenterPack[];
  updateCheckIncomplete: boolean;
}

export interface CenterDetail {
  pack: CenterPack;
  manifest: {
    framework: string;
    permissions?: string[];
    dependencies?: { id: string; version: string }[];
  };
  readme: string | null;
  releaseNotes: string | null;
  signingKeyId: string | null;
  sha256: string;
  installable: boolean;
  installBlockReason: string | null;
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
  const result = await requestApi<{
    packId: string;
    version: string;
    enabled: boolean;
    itemId?: string;
    status?: "pending" | "succeeded" | "failed";
  }>("POST /api/v1/capabilities/center/releases/{id}/install", {
    pathParams: { id },
    body: { expectedInstalledVersion, expectedSha256 },
  });
  if (result.status !== "pending") {
    window.dispatchEvent(new Event("tron:navigation-updated"));
  }
  return result;
}
