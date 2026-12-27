import { useSyncExternalStore } from "react";

import type { CapabilityPageContext } from "./types";

const contexts = new Map<string, CapabilityPageContext>();
const listeners = new Set<() => void>();
let cachedMerged: CapabilityPageContext | null = null;
let cacheDirty = true;
let cachedRouteKey = "";

/**
 * Canonical page metadata keys. These describe the currently visible page and
 * must never be taken from a background / keepAlive / incidental surface of a
 * different pack (P2-15). They are only exposed through the merged context
 * when the current route is the matching capability page.
 */
const PAGE_METADATA_KEYS = [
  "packId",
  "surfaceId",
  "title",
  "path",
  "tabTitle",
  "workspaceCode",
  "workspaceName",
  "target",
] as const;
const PAGE_METADATA_KEY_SET = new Set<string>(PAGE_METADATA_KEYS);

function currentRouteKey(): string {
  if (typeof window === "undefined") return "";
  try {
    return window.location.pathname;
  } catch {
    return "";
  }
}

interface CapabilityRouteIdentity {
  packId: string;
  surfaceId: string;
}

/** The `/capability-pages/{packId}/{surfaceId}` page currently in the URL. */
function readCapabilityRouteIdentity(): CapabilityRouteIdentity | null {
  if (typeof window === "undefined") return null;
  const match = /^\/capability-pages\/([^/]+)\/([^/]+)\/?$/u.exec(window.location.pathname);
  if (!match) return null;
  try {
    return {
      packId: decodeURIComponent(match[1]),
      surfaceId: decodeURIComponent(match[2]),
    };
  } catch {
    return null;
  }
}

function emit(): void {
  for (const listener of Array.from(listeners)) {
    try {
      listener();
    } catch (error) {
      console.warn("[capability-ui] page context listener failed", error);
    }
  }
}

function computeMerged(): CapabilityPageContext | null {
  if (contexts.size === 0) return null;

  // On an active capability page route, the matching pack's context is the
  // sole source for canonical page metadata. This stops a hide/keepAlive page
  // or another pack's widget from overwriting title/path/target for the page
  // the user is actually looking at.
  const route = readCapabilityRouteIdentity();
  if (route) {
    const scoped = contexts.get(route.packId);
    if (!scoped) return null;
    if (scoped.surfaceId !== undefined && scoped.surfaceId !== null && scoped.surfaceId !== route.surfaceId) {
      return null;
    }
    return { ...scoped, packId: route.packId, surfaceId: route.surfaceId };
  }

  // No capability page route: incidental surfaces (composer action, keepAlive
  // page, right-panel tab) may contribute business payload only. Never leak
  // their title/path/target/identity into the host page snapshot.
  const merged: Record<string, unknown> = {};
  for (const context of contexts.values()) {
    for (const [key, value] of Object.entries(context)) {
      if (value === undefined || value === null) continue;
      if (PAGE_METADATA_KEY_SET.has(key)) continue;
      merged[key] = value;
    }
  }
  return Object.keys(merged).length > 0 ? merged as CapabilityPageContext : null;
}

function readMerged(): CapabilityPageContext | null {
  // Route changes do not mutate the context map; invalidate the memo when the
  // pathname changes so route-scoped canonical metadata is re-evaluated.
  const routeKey = currentRouteKey();
  if (routeKey !== cachedRouteKey) {
    cachedRouteKey = routeKey;
    cacheDirty = true;
  }
  if (cacheDirty) {
    cachedMerged = computeMerged();
    cacheDirty = false;
  }
  return cachedMerged;
}

/**
 * Set (or, with `null`, clear) the page context a capability surface
 * contributes to the main assistant's page context. The `packId` is always
 * forced to the owning pack.
 */
export function setCapabilityPageContext(
  packId: string,
  context: CapabilityPageContext | null,
): void {
  if (!packId) return;
  if (context === null || context === undefined) {
    if (!contexts.delete(packId)) return;
  } else {
    if (typeof context !== "object") return;
    const next: CapabilityPageContext = { ...context, packId };
    contexts.delete(packId);
    contexts.set(packId, next);
  }
  cacheDirty = true;
  emit();
}

export function clearCapabilityPageContext(packId: string): void {
  setCapabilityPageContext(packId, null);
}

/** Remove every surface context (loader teardown / sign-out). */
export function resetCapabilityPageContexts(): void {
  if (contexts.size === 0) return;
  contexts.clear();
  cacheDirty = true;
  emit();
}

/**
 * Merged context of all mounted capability surfaces, or `null` when none is
 * active. Hosts merge this into the assistant's page context on submission.
 */
export function getCapabilityPageContext(): CapabilityPageContext | null {
  return readMerged();
}

/**
 * Exact context published by one pack (no cross-pack merge). Hosts that already
 * validated the active capability route should prefer this over the merged
 * snapshot when resolving canonical page fields (P2-15).
 */
export function getCapabilityPageContextForPack(packId: string): CapabilityPageContext | null {
  if (!packId) return null;
  return contexts.get(packId) ?? null;
}

export function subscribeCapabilityPageContext(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useCapabilityPageContext(): CapabilityPageContext | null {
  return useSyncExternalStore(
    subscribeCapabilityPageContext,
    readMerged,
    () => null,
  );
}
