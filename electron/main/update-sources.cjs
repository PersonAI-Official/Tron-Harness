const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const {
  DEFAULT_GITHUB_RELEASE_REPO,
  DEFAULT_PERSON_AI_SERVER_BASE_URL,
  resolveGithubReleaseRepo,
  resolveUpdateServerUrl
} = require("./helpers.cjs");
const {
  DEFAULT_GITHUB_API_BASE_URL,
  DEFAULT_GITHUB_WEB_BASE_URL,
  normalizeGithubRepo
} = require("./github-release.cjs");

const BUILTIN_PERSONAI_ID = "builtin-personai";
const BUILTIN_GITHUB_ID = "builtin-github";
const AUTO_SOURCE_ID = "auto";

function normalizeHttpUrl(value, fieldName) {
  const raw = String(value || "").trim();
  if (!raw) throw new Error(`${fieldName} is required`);
  const parsed = new URL(raw);
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error(`${fieldName} must use http or https`);
  }
  return parsed.toString().replace(/\/+$/, "");
}

function defaultSources({ resourcesDir, versionServerUrl, githubRepo } = {}) {
  const resolvedPersonAiUrl = versionServerUrl
    ?? (resourcesDir ? resolveUpdateServerUrl(resourcesDir) : String(process.env.TRON_VERSION_SERVER_URL || "").trim() || DEFAULT_PERSON_AI_SERVER_BASE_URL);
  const resolvedGithubRepo = githubRepo
    ?? (resourcesDir ? resolveGithubReleaseRepo(resourcesDir) : String(process.env.TRON_GITHUB_RELEASE_REPO || "").trim() || DEFAULT_GITHUB_RELEASE_REPO);

  return [
    {
      id: BUILTIN_PERSONAI_ID,
      name: "PersonAI",
      type: "personai",
      enabled: true,
      builtIn: true,
      priority: 1,
      serverUrl: normalizeHttpUrl(resolvedPersonAiUrl, "serverUrl")
    },
    {
      id: BUILTIN_GITHUB_ID,
      name: "GitHub Release",
      type: "github",
      enabled: true,
      builtIn: true,
      priority: 2,
      githubRepo: normalizeGithubRepo(resolvedGithubRepo),
      githubApiBaseUrl: DEFAULT_GITHUB_API_BASE_URL,
      githubWebBaseUrl: DEFAULT_GITHUB_WEB_BASE_URL
    }
  ];
}

function normalizeSourceRecord(raw, index, builtInFallback = null) {
  if (!raw || typeof raw !== "object") {
    throw new Error("invalid update source record");
  }
  const builtIn = builtInFallback !== null;
  const id = builtIn ? builtInFallback.id : (String(raw.id || "").trim() || `custom-${crypto.randomUUID()}`);
  const type = builtIn ? builtInFallback.type : String(raw.type || "").trim();
  if (type !== "personai" && type !== "github") {
    throw new Error(`unsupported update source type: ${type}`);
  }
  const name = String(raw.name ?? builtInFallback?.name ?? "").trim().slice(0, 80);
  if (!name) {
    throw new Error("update source name is required");
  }
  const enabled = typeof raw.enabled === "boolean" ? raw.enabled : (builtInFallback?.enabled ?? true);
  const priority = Number.isInteger(raw.priority) && raw.priority > 0 ? raw.priority : index + 1;

  if (type === "personai") {
    const serverUrl = normalizeHttpUrl(raw.serverUrl ?? builtInFallback?.serverUrl, "serverUrl");
    return {
      id,
      name,
      type,
      enabled,
      builtIn,
      priority,
      serverUrl
    };
  }

  const githubRepo = normalizeGithubRepo(raw.githubRepo ?? builtInFallback?.githubRepo);
  const githubApiBaseUrl = normalizeHttpUrl(
    String(raw.githubApiBaseUrl || "").trim() || builtInFallback?.githubApiBaseUrl || DEFAULT_GITHUB_API_BASE_URL,
    "githubApiBaseUrl"
  );
  const githubWebBaseUrl = normalizeHttpUrl(
    String(raw.githubWebBaseUrl || "").trim() || builtInFallback?.githubWebBaseUrl || DEFAULT_GITHUB_WEB_BASE_URL,
    "githubWebBaseUrl"
  );
  return {
    id,
    name,
    type,
    enabled,
    builtIn,
    priority,
    githubRepo,
    githubApiBaseUrl,
    githubWebBaseUrl
  };
}

function normalizeSettings(raw, defaults) {
  const defaultById = new Map(defaults.map((item) => [item.id, item]));
  const rawSources = Array.isArray(raw?.sources) ? raw.sources : defaults;
  const seen = new Set();
  const normalized = [];

  rawSources.forEach((item, index) => {
    const itemId = String(item?.id || "").trim();
    const fallback = defaultById.get(itemId) ?? null;
    if (itemId && seen.has(itemId)) return;
    const record = normalizeSourceRecord(item, index, fallback);
    if (seen.has(record.id)) return;
    seen.add(record.id);
    normalized.push(record);
  });

  for (const fallback of defaults) {
    if (!seen.has(fallback.id)) {
      normalized.push({ ...fallback });
    }
  }

  normalized.sort((left, right) => left.priority - right.priority);
  const sources = normalized.map((item, index) => ({ ...item, priority: index + 1 }));

  const requestedActive = String(raw?.activeSourceId || AUTO_SOURCE_ID).trim() || AUTO_SOURCE_ID;
  const activeSource = sources.find((item) => item.id === requestedActive && item.enabled);
  const activeSourceId = activeSource ? activeSource.id : AUTO_SOURCE_ID;

  return { activeSourceId, sources };
}

class UpdateSourceStore {
  constructor(options = {}) {
    this.dataDir = options.dataDir;
    this.resourcesDir = options.resourcesDir;
    this.versionServerUrl = options.versionServerUrl;
    this.githubRepo = options.githubRepo;
    this.filePath = path.join(this.dataDir, "update-sources.json");
  }

  defaults() {
    return defaultSources({
      resourcesDir: this.resourcesDir,
      versionServerUrl: this.versionServerUrl,
      githubRepo: this.githubRepo
    });
  }

  getSettings() {
    const defaults = this.defaults();
    let parsed = null;
    try {
      parsed = JSON.parse(fs.readFileSync(this.filePath, "utf8"));
    } catch (error) {
      if (error?.code !== "ENOENT") {
        return normalizeSettings(null, defaults);
      }
      return normalizeSettings(null, defaults);
    }
    try {
      return normalizeSettings(parsed, defaults);
    } catch {
      return normalizeSettings(null, defaults);
    }
  }

  saveSettings(nextSettings) {
    const normalized = normalizeSettings(nextSettings, this.defaults());
    fs.mkdirSync(path.dirname(this.filePath), { recursive: true });
    const tempPath = `${this.filePath}.${process.pid}.tmp`;
    fs.writeFileSync(tempPath, `${JSON.stringify(normalized, null, 2)}\n`, { mode: 0o600, encoding: "utf8" });
    fs.renameSync(tempPath, this.filePath);
    return normalized;
  }

  setActiveSourceId(activeSourceId) {
    const current = this.getSettings();
    return this.saveSettings({
      ...current,
      activeSourceId: String(activeSourceId || AUTO_SOURCE_ID).trim() || AUTO_SOURCE_ID
    });
  }

  saveSource(sourceInput) {
    const current = this.getSettings();
    const defaults = this.defaults();
    const defaultById = new Map(defaults.map((item) => [item.id, item]));
    const targetId = String(sourceInput?.id || "").trim();
    const existingIndex = targetId ? current.sources.findIndex((item) => item.id === targetId) : -1;
    const builtInFallback = defaultById.get(targetId) ?? null;

    if (existingIndex >= 0) {
      const existing = current.sources[existingIndex];
      const updated = normalizeSourceRecord({ ...existing, ...sourceInput, id: existing.id }, existingIndex, builtInFallback);
      const sources = current.sources.map((item, idx) => (idx === existingIndex ? updated : item));
      return this.saveSettings({ ...current, sources });
    }

    const created = normalizeSourceRecord(sourceInput, current.sources.length, null);
    return this.saveSettings({
      ...current,
      sources: [...current.sources, created]
    });
  }

  deleteSource(sourceId) {
    const targetId = String(sourceId || "").trim();
    const current = this.getSettings();
    const target = current.sources.find((item) => item.id === targetId);
    if (!target) {
      throw new Error("update source not found");
    }
    if (target.builtIn) {
      throw new Error("built-in update sources cannot be deleted");
    }
    const sources = current.sources.filter((item) => item.id !== targetId);
    const activeSourceId = current.activeSourceId === targetId ? AUTO_SOURCE_ID : current.activeSourceId;
    return this.saveSettings({ activeSourceId, sources });
  }

  reorderSources(orderedIds) {
    const current = this.getSettings();
    const byId = new Map(current.sources.map((item) => [item.id, item]));
    const seen = new Set();
    const reordered = [];
    for (const rawId of Array.isArray(orderedIds) ? orderedIds : []) {
      const id = String(rawId || "").trim();
      const item = byId.get(id);
      if (item && !seen.has(id)) {
        seen.add(id);
        reordered.push(item);
      }
    }
    for (const item of current.sources) {
      if (!seen.has(item.id)) reordered.push(item);
    }
    return this.saveSettings({
      ...current,
      sources: reordered.map((item, index) => ({ ...item, priority: index + 1 }))
    });
  }

  resetBuiltInSources() {
    const current = this.getSettings();
    const defaults = this.defaults();
    const defaultById = new Map(defaults.map((item) => [item.id, item]));
    const customSources = current.sources.filter((item) => !defaultById.has(item.id));
    const sources = [...defaults, ...customSources].map((item, index) => ({ ...item, priority: index + 1 }));
    return this.saveSettings({ activeSourceId: AUTO_SOURCE_ID, sources });
  }
}

function createUpdateSourceStore(options) {
  return new UpdateSourceStore(options);
}

module.exports = {
  AUTO_SOURCE_ID,
  BUILTIN_GITHUB_ID,
  BUILTIN_PERSONAI_ID,
  UpdateSourceStore,
  createUpdateSourceStore,
  defaultSources,
  normalizeSettings,
  normalizeSourceRecord
};
