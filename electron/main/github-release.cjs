const path = require("node:path");
const { DEFAULT_GITHUB_RELEASE_REPO } = require("./helpers.cjs");

const DEFAULT_GITHUB_API_BASE_URL = "https://api.github.com";
const DEFAULT_GITHUB_WEB_BASE_URL = "https://github.com";
const GITHUB_USER_AGENT = "Tron-Desktop";
const GITHUB_REPO_PATTERN = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;

function normalizeVersion(value) {
  const version = String(value || "").trim().replace(/^[vV]/, "");
  if (!version || !/^\d+(?:\.\d+)*(?:[-+][0-9A-Za-z.-]+)?$/.test(version)) {
    return "";
  }
  return version;
}

function splitVersion(value) {
  const cleaned = String(value || "").trim().replace(/^[vV]/, "").split("+", 1)[0];
  const dashIndex = cleaned.indexOf("-");
  const core = dashIndex >= 0 ? cleaned.slice(0, dashIndex) : cleaned;
  const prerelease = dashIndex >= 0 ? cleaned.slice(dashIndex + 1) : "";
  const segments = core.split(".").map((segment) => {
    const digits = segment.match(/^\d+/)?.[0];
    return digits ? Number.parseInt(digits, 10) : 0;
  });
  return { segments, prerelease };
}

function compareVersions(left, right) {
  const leftParsed = splitVersion(left);
  const rightParsed = splitVersion(right);
  const length = Math.max(leftParsed.segments.length, rightParsed.segments.length);

  for (let index = 0; index < length; index += 1) {
    const leftValue = leftParsed.segments[index] ?? 0;
    const rightValue = rightParsed.segments[index] ?? 0;
    if (leftValue !== rightValue) {
      return leftValue > rightValue ? 1 : -1;
    }
  }

  if (leftParsed.prerelease === rightParsed.prerelease) return 0;
  if (!leftParsed.prerelease) return 1;
  if (!rightParsed.prerelease) return -1;

  const leftParts = leftParsed.prerelease.split(".");
  const rightParts = rightParsed.prerelease.split(".");
  const preLength = Math.max(leftParts.length, rightParts.length);
  for (let index = 0; index < preLength; index += 1) {
    const leftPart = leftParts[index];
    const rightPart = rightParts[index];
    if (leftPart === undefined) return -1;
    if (rightPart === undefined) return 1;
    const leftNum = /^\d+$/.test(leftPart) ? Number.parseInt(leftPart, 10) : null;
    const rightNum = /^\d+$/.test(rightPart) ? Number.parseInt(rightPart, 10) : null;
    if (leftNum !== null && rightNum !== null) {
      if (leftNum !== rightNum) return leftNum > rightNum ? 1 : -1;
    } else if (leftNum !== null || rightNum !== null) {
      return leftNum !== null ? -1 : 1;
    } else if (leftPart !== rightPart) {
      return leftPart > rightPart ? 1 : -1;
    }
  }

  return 0;
}

function normalizeGithubRepo(value) {
  const raw = String(value || DEFAULT_GITHUB_RELEASE_REPO).trim();
  if (!raw) return DEFAULT_GITHUB_RELEASE_REPO;

  const withoutSuffix = raw.replace(/\.git$/i, "").replace(/\/+$/, "");
  if (GITHUB_REPO_PATTERN.test(withoutSuffix)) {
    return withoutSuffix;
  }

  try {
    const parsed = new URL(withoutSuffix);
    const segments = parsed.pathname.split("/").filter(Boolean);
    if (segments.length >= 2) {
      const candidate = `${segments[0]}/${segments[1]}`;
      if (GITHUB_REPO_PATTERN.test(candidate)) return candidate;
    }
  } catch {
    // Throw a clear validation error below.
  }

  throw new Error(`Invalid GitHub release repository: ${raw}`);
}

function normalizeBaseOrigin(value, fallback) {
  const raw = String(value || fallback).trim().replace(/\/+$/, "");
  const url = new URL(raw);
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error(`Unsupported URL protocol: ${url.protocol}`);
  }
  return url.toString().replace(/\/+$/, "");
}

function validateDownloadUrl(value) {
  const url = new URL(String(value || "").trim());
  const localHttp = url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if ((url.protocol !== "https:" && !localHttp) || url.username || url.password) {
    throw new Error(`Insecure download URL: ${url.href}`);
  }
  return url.href;
}

function decodeHtmlEntities(value) {
  return String(value || "")
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'");
}

function parseSha256Sums(text) {
  const sums = new Map();
  for (const rawLine of String(text || "").split(/\r?\n/)) {
    const match = rawLine.match(/^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$/);
    if (!match) continue;
    const hash = match[1].toLowerCase();
    const rawName = match[2].replace(/^\.\//, "");
    const baseName = path.posix.basename(rawName);
    if (rawName) sums.set(rawName, hash);
    if (baseName) sums.set(baseName, hash);
  }
  return sums;
}

function normalizeApiRelease(release) {
  const tagName = String(release?.tag_name ?? release?.tagName ?? "").trim();
  const version = normalizeVersion(tagName);
  if (!tagName || !version) return null;
  const assets = Array.isArray(release?.assets)
    ? release.assets
      .map((asset) => {
        const name = String(asset?.name || "").trim();
        const downloadUrl = String(asset?.browser_download_url ?? asset?.downloadUrl ?? "").trim();
        if (!name || !downloadUrl) return null;
        const digestMatch = String(asset?.digest || "").trim().match(/^sha256:([0-9a-fA-F]{64})$/i);
        return {
          name,
          downloadUrl,
          size: Number(asset?.size || 0) || 0,
          sha256: digestMatch ? digestMatch[1].toLowerCase() : ""
        };
      })
      .filter(Boolean)
    : [];
  return {
    tagName,
    version,
    prerelease: Boolean(release?.prerelease),
    releaseDate: String(release?.published_at ?? release?.created_at ?? ""),
    assets
  };
}

function parseGithubReleasesAtom(xmlText) {
  const releases = [];
  const seenTags = new Set();
  const entryRegex = /<entry\b[^>]*>([\s\S]*?)<\/entry>/gi;
  let match;
  while ((match = entryRegex.exec(String(xmlText || ""))) !== null) {
    const entry = match[1];
    const linkMatch = entry.match(/<link\b[^>]*href=["']([^"']*\/releases\/tag\/([^"'/?#]+))["'][^>]*>/i);
    const titleMatch = entry.match(/<title\b[^>]*>([\s\S]*?)<\/title>/i);
    const updatedMatch = entry.match(/<updated\b[^>]*>([\s\S]*?)<\/updated>/i);

    let tagName = "";
    if (linkMatch?.[2]) {
      try {
        tagName = decodeURIComponent(decodeHtmlEntities(linkMatch[2])).trim();
      } catch {
        tagName = decodeHtmlEntities(linkMatch[2]).trim();
      }
    } else if (titleMatch?.[1]) {
      tagName = decodeHtmlEntities(titleMatch[1]).trim();
    }

    const version = normalizeVersion(tagName);
    if (!tagName || !version || seenTags.has(tagName)) continue;
    seenTags.add(tagName);
    releases.push({
      tagName,
      version,
      prerelease: false,
      releaseDate: updatedMatch?.[1] ? decodeHtmlEntities(updatedMatch[1]).trim() : "",
      assets: null
    });
  }
  return releases;
}

function parseGithubExpandedAssetsHtml(htmlText, { webBaseUrl = DEFAULT_GITHUB_WEB_BASE_URL } = {}) {
  const baseOrigin = normalizeBaseOrigin(webBaseUrl, DEFAULT_GITHUB_WEB_BASE_URL);
  const assets = [];
  const seen = new Set();
  const hrefRegex = /href=["']([^"']*\/releases\/download\/[^"']+)["']/gi;
  let match;
  while ((match = hrefRegex.exec(String(htmlText || ""))) !== null) {
    const rawHref = decodeHtmlEntities(match[1]).trim();
    if (!rawHref) continue;
    let url;
    try {
      url = new URL(rawHref, `${baseOrigin}/`);
    } catch {
      continue;
    }
    const rawBase = path.posix.basename(url.pathname);
    let name = rawBase;
    try {
      name = decodeURIComponent(rawBase);
    } catch {
      // Keep raw basename when percent-decoding fails.
    }
    if (!name || seen.has(name)) continue;
    seen.add(name);
    assets.push({
      name,
      downloadUrl: url.href,
      size: 0,
      sha256: ""
    });
  }
  return assets;
}

function githubHeaders(accept) {
  return {
    Accept: accept,
    "User-Agent": GITHUB_USER_AGENT
  };
}

async function fetchExpandedAssetsForTag({ repo, tagName, fetchImpl, webBaseUrl = DEFAULT_GITHUB_WEB_BASE_URL, signal }) {
  const baseOrigin = normalizeBaseOrigin(webBaseUrl, DEFAULT_GITHUB_WEB_BASE_URL);
  const url = `${baseOrigin}/${repo}/releases/expanded_assets/${encodeURIComponent(tagName)}`;
  const response = await fetchImpl(url, {
    headers: githubHeaders("text/html,application/xhtml+xml"),
    signal
  });
  if (response.status === 404) {
    return null;
  }
  if (!response.ok) {
    throw new Error(`GitHub expanded assets failed with HTTP ${response.status}`);
  }
  const html = await response.text();
  return parseGithubExpandedAssetsHtml(html, { webBaseUrl: baseOrigin });
}

async function ensureReleaseAssets(release, context) {
  if (Array.isArray(release.assets)) return release;
  const assets = await fetchExpandedAssetsForTag({
    repo: context.repo,
    tagName: release.tagName,
    fetchImpl: context.fetchImpl,
    webBaseUrl: context.webBaseUrl,
    signal: context.signal
  });
  return {
    ...release,
    assets: assets ?? []
  };
}

async function listGithubReleasesViaApi({ repo, fetchImpl, apiBaseUrl, signal }) {
  const baseOrigin = normalizeBaseOrigin(apiBaseUrl, DEFAULT_GITHUB_API_BASE_URL);
  const response = await fetchImpl(`${baseOrigin}/repos/${repo}/releases?per_page=10`, {
    headers: {
      ...githubHeaders("application/vnd.github+json"),
      "X-GitHub-Api-Version": "2022-11-28"
    },
    signal
  });
  if (response.status === 404) {
    return [];
  }
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    const detail = body && typeof body.message === "string" ? body.message : `HTTP ${response.status}`;
    const error = new Error(`GitHub releases API failed: ${detail}`);
    error.status = response.status;
    throw error;
  }
  const payload = await response.json();
  if (!Array.isArray(payload)) {
    throw new Error("GitHub releases API returned unexpected payload");
  }
  return payload
    .filter((item) => item && item.draft !== true)
    .map(normalizeApiRelease)
    .filter(Boolean)
    .sort((left, right) => compareVersions(right.version, left.version));
}

async function listGithubReleasesViaAtom({ repo, fetchImpl, webBaseUrl, signal }) {
  const baseOrigin = normalizeBaseOrigin(webBaseUrl, DEFAULT_GITHUB_WEB_BASE_URL);
  const response = await fetchImpl(`${baseOrigin}/${repo}/releases.atom`, {
    headers: githubHeaders("application/atom+xml, application/xml, text/xml"),
    signal
  });
  if (response.status === 404) {
    return [];
  }
  if (!response.ok) {
    throw new Error(`GitHub releases feed failed with HTTP ${response.status}`);
  }
  const xml = await response.text();
  return parseGithubReleasesAtom(xml)
    .sort((left, right) => compareVersions(right.version, left.version));
}

async function listGithubReleases({
  repo = DEFAULT_GITHUB_RELEASE_REPO,
  fetchImpl,
  apiBaseUrl = DEFAULT_GITHUB_API_BASE_URL,
  webBaseUrl = DEFAULT_GITHUB_WEB_BASE_URL,
  signal
} = {}) {
  if (typeof fetchImpl !== "function") {
    throw new Error("fetch is required for GitHub release lookup");
  }
  const normalizedRepo = normalizeGithubRepo(repo);
  try {
    return await listGithubReleasesViaApi({ repo: normalizedRepo, fetchImpl, apiBaseUrl, signal });
  } catch (apiError) {
    try {
      return await listGithubReleasesViaAtom({ repo: normalizedRepo, fetchImpl, webBaseUrl, signal });
    } catch (_atomError) {
      throw apiError;
    }
  }
}

async function findGithubReleaseByTagViaApi({ repo, tagName, fetchImpl, apiBaseUrl, signal }) {
  const baseOrigin = normalizeBaseOrigin(apiBaseUrl, DEFAULT_GITHUB_API_BASE_URL);
  const response = await fetchImpl(`${baseOrigin}/repos/${repo}/releases/tags/${encodeURIComponent(tagName)}`, {
    headers: {
      ...githubHeaders("application/vnd.github+json"),
      "X-GitHub-Api-Version": "2022-11-28"
    },
    signal
  });
  if (response.status === 404) return null;
  if (!response.ok) {
    const error = new Error(`GitHub release tag lookup failed with HTTP ${response.status}`);
    error.status = response.status;
    throw error;
  }
  const payload = await response.json();
  if (!payload || payload.draft === true) return null;
  return normalizeApiRelease(payload);
}

async function findGithubReleaseByVersion({
  repo = DEFAULT_GITHUB_RELEASE_REPO,
  version,
  fetchImpl,
  apiBaseUrl = DEFAULT_GITHUB_API_BASE_URL,
  webBaseUrl = DEFAULT_GITHUB_WEB_BASE_URL,
  signal
} = {}) {
  if (typeof fetchImpl !== "function") {
    throw new Error("fetch is required for GitHub release lookup");
  }
  const normalizedVersion = normalizeVersion(version);
  if (!normalizedVersion) return null;
  const normalizedRepo = normalizeGithubRepo(repo);
  const candidateTags = normalizedVersion ? [normalizedVersion, `v${normalizedVersion}`] : [];

  let lastError = null;
  for (const tagName of candidateTags) {
    try {
      const apiRelease = await findGithubReleaseByTagViaApi({
        repo: normalizedRepo,
        tagName,
        fetchImpl,
        apiBaseUrl,
        signal
      });
      lastError = null;
      if (apiRelease && normalizeVersion(apiRelease.version) === normalizedVersion) {
        return apiRelease;
      }
    } catch (error) {
      lastError = error;
      try {
        const assets = await fetchExpandedAssetsForTag({
          repo: normalizedRepo,
          tagName,
          fetchImpl,
          webBaseUrl,
          signal
        });
        lastError = null;
        if (assets) {
          return {
            tagName,
            version: normalizedVersion,
            prerelease: false,
            releaseDate: "",
            assets
          };
        }
      } catch (webError) {
        lastError = webError;
      }
    }
  }

  if (lastError) throw lastError;
  return null;
}

function isIgnoredAssetName(lowerName) {
  return !lowerName
    || lowerName === "sha256sums"
    || lowerName.endsWith(".blockmap")
    || lowerName.endsWith(".yml")
    || lowerName.endsWith(".yaml")
    || lowerName.endsWith(".txt")
    || lowerName.endsWith(".sig")
    || lowerName.endsWith(".asc");
}

function matchesArchToken(lowerName, tokens) {
  return tokens.some((token) => new RegExp(`(^|[^a-z0-9])${token}([^a-z0-9]|$)`).test(lowerName));
}

function selectGithubDesktopAsset(assets, { platformName, archName, linuxExtension = "" } = {}) {
  const candidates = (Array.isArray(assets) ? assets : []).filter((asset) => {
    const lower = String(asset?.name || "").toLowerCase();
    return !isIgnoredAssetName(lower) && !lower.includes("wsl");
  });

  if (platformName === "win32") {
    const exeAssets = candidates.filter((asset) => asset.name.toLowerCase().endsWith(".exe"));
    if (archName === "x64") {
      return exeAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["x64", "x86_64", "amd64", "win64"]))
        ?? exeAssets.find((asset) => !matchesArchToken(asset.name.toLowerCase(), ["arm64", "aarch64", "ia32", "x86"]))
        ?? null;
    }
    if (archName === "arm64") {
      return exeAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["arm64", "aarch64"])) ?? null;
    }
    if (archName === "ia32") {
      return exeAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["ia32", "x86", "win32"]))
        ?? null;
    }
    return exeAssets[0] ?? null;
  }

  if (platformName === "darwin") {
    const dmgAssets = candidates.filter((asset) => asset.name.toLowerCase().endsWith(".dmg"));
    if (archName === "arm64") {
      return dmgAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["arm64", "aarch64", "apple-silicon"]))
        ?? dmgAssets.find((asset) => !matchesArchToken(asset.name.toLowerCase(), ["x64", "x86_64", "intel"]))
        ?? null;
    }
    if (archName === "x64") {
      return dmgAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["x64", "x86_64", "intel"]))
        ?? dmgAssets.find((asset) => !matchesArchToken(asset.name.toLowerCase(), ["arm64", "aarch64", "apple-silicon"]))
        ?? null;
    }
    return dmgAssets[0] ?? null;
  }

  if (platformName === "linux") {
    const normalizedExt = String(linuxExtension || "").trim().toLowerCase();
    if (!normalizedExt) return null;
    const formatAssets = candidates.filter((asset) => asset.name.toLowerCase().endsWith(normalizedExt));
    if (archName === "x64") {
      return formatAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["x86_64", "amd64", "x64"])) ?? null;
    }
    if (archName === "arm64") {
      return formatAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["arm64", "aarch64"])) ?? null;
    }
    if (archName === "ia32") {
      return formatAssets.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["ia32", "i386", "i686", "x86"])) ?? null;
    }
    return formatAssets[0] ?? null;
  }

  return null;
}

function selectGithubWslAsset(assets, { architecture } = {}) {
  const candidates = (Array.isArray(assets) ? assets : []).filter((asset) => {
    const lower = String(asset?.name || "").toLowerCase();
    return lower.includes("wsl")
      && (lower.endsWith(".tar.gz") || lower.endsWith(".tgz") || lower.endsWith(".zip"));
  });

  if (architecture === "x86_64") {
    return candidates.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["x86_64", "amd64", "x64"])) ?? null;
  }
  if (architecture === "aarch64") {
    return candidates.find((asset) => matchesArchToken(asset.name.toLowerCase(), ["aarch64", "arm64"])) ?? null;
  }
  return null;
}

async function resolveGithubAssetSha256({ release, asset, fetchImpl, signal }) {
  if (asset?.sha256) return asset.sha256;
  const sumsAsset = (Array.isArray(release?.assets) ? release.assets : []).find(
    (item) => String(item?.name || "").toUpperCase() === "SHA256SUMS"
  );
  if (!sumsAsset?.downloadUrl || typeof fetchImpl !== "function") return "";
  try {
    const url = validateDownloadUrl(sumsAsset.downloadUrl);
    const response = await fetchImpl(url, {
      headers: githubHeaders("text/plain"),
      signal
    });
    if (!response.ok) return "";
    const text = await response.text();
    const sums = parseSha256Sums(text);
    return sums.get(asset.name) ?? "";
  } catch {
    return "";
  }
}

module.exports = {
  DEFAULT_GITHUB_API_BASE_URL,
  DEFAULT_GITHUB_RELEASE_REPO,
  DEFAULT_GITHUB_WEB_BASE_URL,
  GITHUB_USER_AGENT,
  compareVersions,
  ensureReleaseAssets,
  findGithubReleaseByVersion,
  listGithubReleases,
  normalizeGithubRepo,
  normalizeVersion,
  parseGithubExpandedAssetsHtml,
  parseGithubReleasesAtom,
  parseSha256Sums,
  resolveGithubAssetSha256,
  selectGithubDesktopAsset,
  selectGithubWslAsset,
  validateDownloadUrl
};
