import { useEffect, useSyncExternalStore } from "react";

import { CAPABILITY_RESOURCES_CHANGED } from "@/domain/skill/api/skillApi";
import { buildResolvedApiUrl } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { fetchAgentAvatars, type AgentAvatarApiRecord } from "../api/agentManagementApi";

export const DEFAULT_AGENT_AVATAR_ID = "robot";
export const BUILTIN_AGENT_AVATAR_SOURCE = "builtin";

const DEFAULT_SOURCE_PRIORITY = 100;
const REMOTE_RETRY_COOLDOWN_MS = 5_000;

export interface AgentAvatarOption {
  id: string;
  source: string;
  groupId: string;
  groupLabel?: string;
  /** Explicit localized labels (used for dynamic providers like capability packs). */
  labelMap?: Record<string, string>;
  /** Fallback text when `labelMap` has no match (built-in avatars use i18n keys). */
  label?: string;
  src: string;
  pixelated: boolean;
}

/**
 * Extension point for adding new selectable agent avatar sources without
 * modifying `AgentAvatar` or `AgentAvatarPicker` (Open-Closed Principle).
 */
export interface AgentAvatarSource {
  id: string;
  /** Lower values appear earlier and win ID collisions (built-in = 0, remote = 100). */
  priority?: number;
  list(): readonly AgentAvatarOption[];
}

export interface AgentAvatarRegistrySnapshot {
  version: number;
  options: readonly AgentAvatarOption[];
  byId: ReadonlyMap<string, AgentAvatarOption>;
}

export function resolveLocalizedAvatarLabel(
  option: AgentAvatarOption,
  locale: string,
  translateBuiltin: (id: string) => string,
): string {
  if (option.source === BUILTIN_AGENT_AVATAR_SOURCE && !option.labelMap) {
    return translateBuiltin(option.id);
  }
  const map = option.labelMap;
  if (map) {
    const normalized = locale.trim();
    if (normalized && map[normalized]) return map[normalized];
    const prefix = normalized.split("-")[0]?.toLowerCase();
    if (prefix) {
      const matched = Object.entries(map).find(
        ([key, value]) => key.toLowerCase().startsWith(prefix) && value.trim(),
      );
      if (matched) return matched[1];
    }
    const preferred = map["zh-CN"] || map["en-US"] || Object.values(map).find((value) => value.trim());
    if (preferred) return preferred;
  }
  return option.label || option.id;
}

interface RegisteredSource {
  source: AgentAvatarSource;
  priority: number;
  order: number;
}

const sources: RegisteredSource[] = [];
const listeners = new Set<() => void>();
let registrationSeq = 0;
let snapshotVersion = 0;
let cachedSnapshot: AgentAvatarRegistrySnapshot = {
  version: 0,
  options: [],
  byId: new Map(),
};

let remoteAvatars: AgentAvatarOption[] = [];
let remoteLoaded = false;
let remoteRetryAfter = 0;
let remoteInFlight: Promise<void> | null = null;
let remoteRefreshQueued = false;
let eventBound = false;

function rebuildSnapshot() {
  const byId = new Map<string, AgentAvatarOption>();
  const options: AgentAvatarOption[] = [];
  for (const entry of sources) {
    for (const option of entry.source.list()) {
      if (!byId.has(option.id)) {
        byId.set(option.id, option);
        options.push(option);
      }
    }
  }
  snapshotVersion += 1;
  cachedSnapshot = {
    version: snapshotVersion,
    options,
    byId,
  };
}

function emit() {
  rebuildSnapshot();
  for (const listener of Array.from(listeners)) {
    try {
      listener();
    } catch {
      // Keep notifying remaining subscribers.
    }
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot(): AgentAvatarRegistrySnapshot {
  return cachedSnapshot;
}

export function registerAgentAvatarSource(source: AgentAvatarSource): () => void {
  const priority = source.priority ?? DEFAULT_SOURCE_PRIORITY;
  const existingIndex = sources.findIndex((item) => item.source.id === source.id);
  const order = existingIndex >= 0 ? sources[existingIndex].order : registrationSeq++;
  const entry: RegisteredSource = { source, priority, order };
  if (existingIndex >= 0) {
    sources[existingIndex] = entry;
  } else {
    sources.push(entry);
  }
  sources.sort((left, right) => left.priority - right.priority || left.order - right.order);
  emit();
  return () => {
    const index = sources.findIndex((item) => item.source === source);
    if (index >= 0) {
      sources.splice(index, 1);
      emit();
    }
  };
}

function normalizeRemoteAvatar(record: AgentAvatarApiRecord): AgentAvatarOption | null {
  if (!record.id || !record.imageUrl) return null;
  // Reject non-relative unexpected schemes; only serve relative API paths or http(s).
  const isSafeUrl = record.imageUrl.startsWith("/")
    || record.imageUrl.startsWith("https://")
    || record.imageUrl.startsWith("http://");
  if (!isSafeUrl) return null;
  const src = record.imageUrl.startsWith("/")
    ? buildResolvedApiUrl(record.imageUrl)
    : record.imageUrl;
  const groupId = record.providerId
    ? `${record.source}:${record.providerId}`
    : record.source;
  return {
    id: record.id,
    source: record.source,
    groupId,
    groupLabel: record.providerName,
    labelMap: record.label,
    src,
    pixelated: Boolean(record.pixelated),
  };
}

registerAgentAvatarSource({
  id: "remote-providers",
  priority: DEFAULT_SOURCE_PRIORITY,
  list: () => remoteAvatars,
});

function ensureRemoteEventListener() {
  if (eventBound || typeof window === "undefined") return;
  eventBound = true;
  window.addEventListener(CAPABILITY_RESOURCES_CHANGED, () => {
    remoteRetryAfter = 0;
    void refreshAgentAvatars();
  });
}

export async function refreshAgentAvatars(): Promise<void> {
  if (getServiceDataSource("agent") !== "api") {
    if (remoteAvatars.length > 0) {
      remoteAvatars = [];
      emit();
    }
    remoteLoaded = true;
    remoteRetryAfter = 0;
    return;
  }
  if (remoteInFlight) {
    remoteRefreshQueued = true;
    return remoteInFlight;
  }
  const pending = fetchAgentAvatars()
    .then((records) => {
      remoteAvatars = records
        .filter((record) => record.source !== BUILTIN_AGENT_AVATAR_SOURCE)
        .map(normalizeRemoteAvatar)
        .filter((option): option is AgentAvatarOption => option !== null);
      remoteLoaded = true;
      remoteRetryAfter = 0;
      emit();
    })
    .catch(() => {
      // Allow automatic retry after a brief cooldown instead of permanently sticking empty.
      remoteRetryAfter = Date.now() + REMOTE_RETRY_COOLDOWN_MS;
    })
    .finally(() => {
      if (remoteInFlight === pending) remoteInFlight = null;
      if (remoteRefreshQueued) {
        remoteRefreshQueued = false;
        void refreshAgentAvatars();
      }
    });
  remoteInFlight = pending;
  return pending;
}

export function useAgentAvatarRegistry(): AgentAvatarRegistrySnapshot {
  const snapshot = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  useEffect(() => {
    ensureRemoteEventListener();
    if (
      !remoteLoaded
      && Date.now() >= remoteRetryAfter
      && getServiceDataSource("agent") === "api"
    ) {
      void refreshAgentAvatars();
    }
  }, []);
  return snapshot;
}

export function useAgentAvatarOptions(): readonly AgentAvatarOption[] {
  return useAgentAvatarRegistry().options;
}

export function useAgentAvatarOption(avatarId?: string): AgentAvatarOption | undefined {
  const snapshot = useAgentAvatarRegistry();
  if (avatarId) {
    const matched = snapshot.byId.get(avatarId);
    if (matched) return matched;
  }
  return snapshot.byId.get(DEFAULT_AGENT_AVATAR_ID) ?? snapshot.options[0];
}

export function getFallbackAgentAvatarOption(): AgentAvatarOption | undefined {
  return cachedSnapshot.byId.get(DEFAULT_AGENT_AVATAR_ID) ?? cachedSnapshot.options[0];
}
