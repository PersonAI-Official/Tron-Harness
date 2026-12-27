import { useSyncExternalStore } from "react";

import {
  CAPABILITY_SLOT_NAMES,
  isCapabilitySlotName,
  type CapabilitySlotComponent,
  type CapabilitySlotEntry,
  type CapabilitySlotMode,
  type CapabilitySlotName,
  type CapabilitySurfaceDescriptor,
  type CapabilityUiContext,
} from "./types";

type Listener = () => void;

interface PackDescriptorIndex {
  bySurface: Map<string, CapabilitySurfaceDescriptor>;
  ownerToken?: number;
}

interface TrackedDisposer {
  dispose: () => void;
  ownerToken?: number;
}

const DEFAULT_ORDER = 100;

function normalizeRole(value: unknown): string | null {
  if (!value || typeof value !== "object") return null;
  const role = (value as { role?: unknown }).role;
  return typeof role === "string" ? role.toLowerCase() : null;
}

/**
 * Whether a surface declared with `scopes` should appear for a right-panel
 * scope. Scopeless surfaces apply everywhere; an omitted scope matches all.
 */
export function capabilitySurfaceMatchesScope(
  surface: Pick<CapabilitySurfaceDescriptor, "scopes">,
  scope: string | null | undefined,
): boolean {
  if (!scope) return true;
  if (!surface.scopes || surface.scopes.length === 0) return true;
  return surface.scopes.includes(scope);
}

/** Sort helper: `order` ascending (default 100), then registration order. */
export function sortCapabilitySlotEntries(
  entries: readonly CapabilitySlotEntry[],
): CapabilitySlotEntry[] {
  return [...entries].sort((left, right) => {
    const orderDelta = (left.order ?? DEFAULT_ORDER) - (right.order ?? DEFAULT_ORDER);
    return orderDelta !== 0 ? orderDelta : left.sequence - right.sequence;
  });
}

export interface CapabilitySlotQuery {
  name: CapabilitySlotName;
  packId?: string;
  surfaceId?: string;
  scope?: string;
  message?: unknown;
  placement?: "actions" | "addon";
  toolResult?: { toolName?: string; callName?: string; toolId?: string };
  matchTool?: string;
  mode?: CapabilitySlotMode;
}

/** How `chain` mode picks its single winning registration. */
export type CapabilitySlotChainMatcher = "match-tools";

/** Dedicated outlet wrapper used for a slot (see `SlotOutlet`). */
export type CapabilitySlotOutletWrapper = "tool-card";

/**
 * Resolution policy of one host slot: how its registrations are filtered,
 * combined, matched and rendered. `SLOT_POLICIES` is the single host-side slot
 * table; adding a slot means adding a policy entry (and its mount point), not
 * editing the generic resolver or `SlotOutlet`.
 */
export interface CapabilitySlotResolutionPolicy {
  /** Default combination mode when the outlet does not override it. */
  mode: CapabilitySlotMode;
  /** Restrict registrations to the active right-panel `scope` when supplied. */
  filtersScope?: boolean;
  /** Apply `placement` / `messageRoles` filtering for message actions. */
  filtersMessage?: boolean;
  /** Matcher used by `chain` mode. */
  chainMatcher?: CapabilitySlotChainMatcher;
  /** Dedicated outlet wrapper used by `SlotOutlet`. */
  wrapper?: CapabilitySlotOutletWrapper;
}

export const SLOT_POLICIES: Record<CapabilitySlotName, CapabilitySlotResolutionPolicy> = {
  page: { mode: "keyed" },
  "sidebar.widget": { mode: "keyed" },
  "topbar.action": { mode: "list" },
  "right-panel.tab": { mode: "keyed", filtersScope: true },
  "bottom-panel.tab": { mode: "keyed" },
  "shell.overlay": { mode: "list" },
  "workspace.home": { mode: "list" },
  "settings.page": { mode: "keyed" },
  "chat.composer.action": { mode: "list" },
  "chat.tool-card": { mode: "chain", chainMatcher: "match-tools", wrapper: "tool-card" },
  "chat.message.action": { mode: "list", filtersMessage: true },
};

/** Combination mode of each declared slot, derived from `SLOT_POLICIES`. */
export const CAPABILITY_SLOT_MODES = Object.fromEntries(
  CAPABILITY_SLOT_NAMES.map((name) => [name, SLOT_POLICIES[name].mode]),
) as Record<CapabilitySlotName, CapabilitySlotMode>;

/**
 * Every tool identity a `chat.tool-card` `matchTools` entry may name: the
 * runtime call name, the displayed tool name and the backend
 * `tool.descriptor.id` (e.g. `tron.pomodoro_start`).
 */
export function capabilityToolMatchNames(query: CapabilitySlotQuery): Set<string> {
  const toolNames = new Set<string>();
  if (typeof query.matchTool === "string" && query.matchTool) toolNames.add(query.matchTool);
  if (typeof query.toolResult?.toolName === "string" && query.toolResult.toolName) {
    toolNames.add(query.toolResult.toolName);
  }
  if (typeof query.toolResult?.callName === "string" && query.toolResult.callName) {
    toolNames.add(query.toolResult.callName);
  }
  if (typeof query.toolResult?.toolId === "string" && query.toolResult.toolId) {
    toolNames.add(query.toolResult.toolId);
  }
  return toolNames;
}

/**
 * Pure slot resolution shared by `SlotOutlet` and host-side tab/menu builders.
 * Applies pack/surface/scope/messageRole/placement filters, sorts by `order`
 * then registration order, and finally applies the slot's policy
 * (`SLOT_POLICIES`) for filtering, chain matching and combination mode.
 */
export function resolveCapabilitySlotEntries(
  entries: readonly CapabilitySlotEntry[],
  query: CapabilitySlotQuery,
): CapabilitySlotEntry[] {
  const policy = SLOT_POLICIES[query.name];
  const mode = query.mode ?? policy.mode;
  let candidates = entries.filter((entry) => {
    if (entry.slot !== query.name) return false;
    if (query.packId !== undefined && entry.packId !== query.packId) return false;
    if (query.surfaceId !== undefined && entry.surfaceId !== query.surfaceId) return false;
    if (policy.filtersScope && query.scope !== undefined
      && !capabilitySurfaceMatchesScope(entry, query.scope)) {
      return false;
    }
    if (policy.filtersMessage) {
      const placement = query.placement ?? "actions";
      if ((entry.placement ?? "actions") !== placement) return false;
      const role = normalizeRole(query.message);
      if (role && entry.messageRoles && entry.messageRoles.length > 0) {
        if (!entry.messageRoles.map((item) => item.toLowerCase()).includes(role)) {
          return false;
        }
      }
    }
    return true;
  });

  candidates = sortCapabilitySlotEntries(candidates);

  if (mode === "chain") {
    if (policy.chainMatcher === "match-tools") {
      const toolNames = capabilityToolMatchNames(query);
      if (toolNames.size === 0) return [];
      const matched = candidates.find((entry) => (
        entry.matchTools?.some((tool: string) => toolNames.has(tool))
      ));
      return matched ? [matched] : [];
    }
    return candidates.slice(0, 1);
  }
  if (mode === "single") return candidates.slice(0, 1);
  return candidates;
}

/**
 * In-memory capability slot registry. Plugins register through
 * `ctx.slots.register(surfaceId, Component)`; the loader feeds descriptors and
 * calls `disposePack(packId)` (LIFO) when a pack is unloaded/reloaded.
 */
export class SlotRegistry {
  private entries: CapabilitySlotEntry[] = [];
  private sequence = 0;
  private descriptors = new Map<string, PackDescriptorIndex>();
  private disposers = new Map<string, TrackedDisposer[]>();
  private listeners = new Set<Listener>();

  subscribe = (listener: Listener): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): readonly CapabilitySlotEntry[] => this.entries;

  getServerSnapshot = (): readonly CapabilitySlotEntry[] => this.entries;

  private emit(): void {
    for (const listener of Array.from(this.listeners)) {
      try {
        listener();
      } catch (error) {
        console.warn("[capability-ui] slot registry listener failed", error);
      }
    }
  }

  private setEntries(next: CapabilitySlotEntry[]): void {
    this.entries = next;
    this.emit();
  }

  /**
   * Replace the descriptor index for a pack (the catalogue's surface list).
   * `ownerToken` identifies the loader generation that owns this descriptor set.
   */
  setPackDescriptors(
    packId: string,
    surfaces: readonly CapabilitySurfaceDescriptor[],
    ownerToken?: number,
  ): void {
    const bySurface = new Map<string, CapabilitySurfaceDescriptor>();
    for (const surface of surfaces) {
      if (surface && typeof surface.id === "string" && isCapabilitySlotName(surface.slot)) {
        bySurface.set(surface.id, surface);
      }
    }
    this.descriptors.set(packId, {
      bySurface,
      ...(ownerToken !== undefined ? { ownerToken } : {}),
    });
  }

  clearPackDescriptors(packId: string, ownerToken?: number): void {
    const current = this.descriptors.get(packId);
    if (!current) return;
    // A stale load must not drop a newer generation's descriptors.
    if (ownerToken !== undefined && current.ownerToken !== ownerToken) return;
    this.descriptors.delete(packId);
  }

  getDescriptor(
    packId: string,
    surfaceId: string,
    ownerToken?: number,
  ): CapabilitySurfaceDescriptor | undefined {
    const current = this.descriptors.get(packId);
    if (!current) return undefined;
    if (ownerToken !== undefined && current.ownerToken !== ownerToken) return undefined;
    return current.bySurface.get(surfaceId);
  }

  /**
   * Register the component for a surface declared in the pack's surfaces.json.
   * A repeated registration for the same pack/surface replaces the previous
   * one; each returned disposer only removes the registration it created.
   * When `ownerToken` is supplied, registration is ignored unless that token
   * still owns the pack descriptors (stale load protection).
   */
  register(
    packId: string,
    surfaceId: string,
    component: CapabilitySlotComponent,
    ctx: CapabilityUiContext,
    ownerToken?: number,
  ): () => void {
    const descriptor = this.getDescriptor(packId, surfaceId, ownerToken);
    if (!descriptor || !isCapabilitySlotName(descriptor.slot)) {
      console.warn(
        `[capability-ui] ignored slot registration for undeclared or stale surface ${packId}/${surfaceId}`,
      );
      return () => {};
    }
    // React.memo / forwardRef / lazy produce exotic component objects
    // ($$typeof) rather than plain functions; accept those too.
    const isComponent = typeof component === "function"
      || (typeof component === "object"
        && component !== null
        && "$$typeof" in (component as unknown as Record<string, unknown>));
    if (!isComponent) {
      console.warn(
        `[capability-ui] ignored non-component registration for ${packId}/${surfaceId}`,
      );
      return () => {};
    }
    const sequence = ++this.sequence;
    const entry: CapabilitySlotEntry = {
      packId,
      surfaceId,
      slot: descriptor.slot,
      order: descriptor.order,
      title: descriptor.title,
      icon: descriptor.icon,
      matchTools: descriptor.matchTools,
      messageRoles: descriptor.messageRoles,
      scopes: descriptor.scopes,
      placement: descriptor.placement,
      component,
      ctx,
      descriptor,
      sequence,
      ...(ownerToken !== undefined ? { ownerToken } : {}),
    };
    // Drop any previous registration for this pack/surface (hot re-register).
    const withoutOld = this.entries.filter(
      (item) => !(item.packId === packId && item.surfaceId === surfaceId),
    );
    this.setEntries([...withoutOld, entry]);

    let disposed = false;
    return () => {
      if (disposed) return;
      disposed = true;
      const next = this.entries.filter((item) => item.sequence !== sequence);
      if (next.length !== this.entries.length) this.setEntries(next);
    };
  }

  /** Track an `onDispose` callback for a pack; returns an untrack function. */
  trackDisposer(packId: string, dispose: () => void, ownerToken?: number): () => void {
    if (typeof dispose !== "function") return () => {};
    const tracked: TrackedDisposer = {
      dispose,
      ...(ownerToken !== undefined ? { ownerToken } : {}),
    };
    const list = this.disposers.get(packId) ?? [];
    list.push(tracked);
    this.disposers.set(packId, list);
    return () => {
      const current = this.disposers.get(packId);
      if (!current) return;
      const index = current.indexOf(tracked);
      if (index >= 0) current.splice(index, 1);
      if (current.length === 0) this.disposers.delete(packId);
    };
  }

  /** Remove all slot entries of a pack without running its disposers. */
  removePackEntries(packId: string, ownerToken?: number): void {
    const next = this.entries.filter((item) => !(
      item.packId === packId
      && (ownerToken === undefined || item.ownerToken === ownerToken)
    ));
    if (next.length !== this.entries.length) this.setEntries(next);
  }

  /**
   * Unload a pack: run every tracked disposer in reverse (LIFO) order, then
   * remove remaining slot registrations and descriptors.
   * With `ownerToken`, only state belonging to that exact load is removed so
   * a stale/failed load can never tear down a newer generation's slots.
   */
  disposePack(packId: string, ownerToken?: number): void {
    const list = this.disposers.get(packId) ?? [];
    const owned: TrackedDisposer[] = [];
    const rest: TrackedDisposer[] = [];
    for (const entry of list) {
      if (ownerToken === undefined || entry.ownerToken === ownerToken) owned.push(entry);
      else rest.push(entry);
    }
    if (rest.length > 0) this.disposers.set(packId, rest);
    else this.disposers.delete(packId);
    for (let index = owned.length - 1; index >= 0; index -= 1) {
      try {
        owned[index].dispose();
      } catch (error) {
        console.warn(`[capability-ui] dispose callback failed for pack ${packId}`, error);
      }
    }
    this.removePackEntries(packId, ownerToken);
    this.clearPackDescriptors(packId, ownerToken);
  }

  /** Removes every registration and descriptor (used when the loader unmounts). */
  reset(): void {
    this.descriptors.clear();
    this.disposers.clear();
    this.entries = [];
    this.emit();
  }
}

/** The single host-wide slot registry. */
export const slotRegistry = new SlotRegistry();

/** Subscribe a component to all registry changes. */
export function useCapabilitySlotEntries(): readonly CapabilitySlotEntry[] {
  return useSyncExternalStore(
    slotRegistry.subscribe,
    slotRegistry.getSnapshot,
    slotRegistry.getServerSnapshot,
  );
}

export function getCapabilitySlotEntries(): readonly CapabilitySlotEntry[] {
  return slotRegistry.getSnapshot();
}
