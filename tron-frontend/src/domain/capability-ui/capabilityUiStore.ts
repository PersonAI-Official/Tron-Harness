import { useMemo, useSyncExternalStore } from "react";

import type {
  CapabilitySurfacePack,
  CapabilitySurfaceDescriptor,
} from "./types";

export interface CapabilityCatalogState {
  packs: CapabilitySurfacePack[];
  /** True only while the very first catalogue request is in flight. */
  loading: boolean;
  error: string | null;
  /** True once a catalogue request completed (successfully or not). */
  loaded: boolean;
  revision: number;
}

export interface CapabilitySettingsPageItem {
  packId: string;
  packName: string;
  surfaceId: string;
  title: Record<string, string>;
  icon?: string;
}

const initialState: CapabilityCatalogState = {
  packs: [],
  loading: false,
  error: null,
  loaded: false,
  revision: 0,
};

let state: CapabilityCatalogState = initialState;
const listeners = new Set<() => void>();
let refreshHandler: (() => void) | null = null;

function emit(): void {
  for (const listener of Array.from(listeners)) {
    try {
      listener();
    } catch (error) {
      console.warn("[capability-ui] catalog listener failed", error);
    }
  }
}

export function subscribeCapabilityCatalog(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getCapabilityCatalogState(): CapabilityCatalogState {
  return state;
}

/** Non-hook snapshot: empty before the loader has fetched the catalogue. */
export function getCapabilityCatalogSnapshot(): CapabilitySurfacePack[] {
  return state.packs;
}

export function getCapabilitySurfacePack(packId: string): CapabilitySurfacePack | undefined {
  return state.packs.find((pack) => pack.packId === packId);
}

export function setCapabilityCatalog(packs: CapabilitySurfacePack[]): void {
  state = {
    packs,
    loading: false,
    error: null,
    loaded: true,
    revision: state.revision + 1,
  };
  emit();
}

export function setCapabilityCatalogLoading(loading: boolean): void {
  // Background refreshes keep `loading` false so host chrome does not flicker.
  const nextLoading = loading ? !state.loaded : false;
  if (state.loading === nextLoading) return;
  state = {
    ...state,
    loading: nextLoading,
    error: nextLoading ? null : state.error,
  };
  emit();
}

export function setCapabilityCatalogError(error: string | null): void {
  state = {
    ...state,
    loading: false,
    error,
    loaded: true,
    revision: state.revision + 1,
  };
  emit();
}

export function resetCapabilityCatalog(): void {
  state = { ...initialState, revision: state.revision + 1 };
  emit();
}

/** Update the cached grant list after a successful PUT /permissions. */
export function updateCapabilityPackGrants(packId: string, grants: string[]): void {
  let changed = false;
  const packs = state.packs.map((pack) => {
    if (pack.packId !== packId) return pack;
    const unique = Array.from(new Set(grants));
    if (
      unique.length === pack.grants.length
      && unique.every((permission) => pack.grants.includes(permission))
    ) {
      return pack;
    }
    changed = true;
    return { ...pack, grants: unique };
  });
  if (!changed) return;
  state = { ...state, packs, revision: state.revision + 1 };
  emit();
}

export function registerCapabilityCatalogRefresh(handler: (() => void) | null): () => void {
  refreshHandler = handler;
  return () => {
    if (refreshHandler === handler) refreshHandler = null;
  };
}

/** Ask the mounted loader to refetch the catalogue. No-op before mount. */
export function refreshCapabilityCatalog(): void {
  refreshHandler?.();
}

export function useCapabilityCatalog(): {
  packs: CapabilitySurfacePack[];
  loading: boolean;
  error: string | null;
  refresh: () => void;
} {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityCatalog,
    getCapabilityCatalogState,
    getCapabilityCatalogState,
  );
  return useMemo(() => ({
    packs: snapshot.packs,
    loading: snapshot.loading,
    error: snapshot.error,
    refresh: refreshCapabilityCatalog,
  }), [snapshot.packs, snapshot.loading, snapshot.error]);
}

export function useCapabilityPackSurfaces(
  packId: string,
): CapabilitySurfacePack | undefined {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityCatalog,
    getCapabilityCatalogState,
    getCapabilityCatalogState,
  );
  return useMemo(
    () => snapshot.packs.find((pack) => pack.packId === packId),
    [snapshot.packs, packId],
  );
}

/** True once the catalogue has been fetched at least once. */
export function useCapabilityUiReady(): boolean {
  return useSyncExternalStore(
    subscribeCapabilityCatalog,
    () => state.loaded,
    () => state.loaded,
  );
}

/** Monotonic catalogue revision; useful to re-run derived host selectors. */
export function useCapabilityRuntimeVersion(): number {
  return useSyncExternalStore(
    subscribeCapabilityCatalog,
    () => state.revision,
    () => state.revision,
  );
}

function settingsDescriptorOrder(surface: CapabilitySurfaceDescriptor): number {
  return surface.order ?? 100;
}

/** Dynamic settings pages (`slot: "settings.page"`) for nav + Cmd+K search. */
export function useCapabilitySettingsPages(): CapabilitySettingsPageItem[] {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityCatalog,
    getCapabilityCatalogState,
    getCapabilityCatalogState,
  );
  return useMemo(() => {
    const items: CapabilitySettingsPageItem[] = [];
    for (const pack of snapshot.packs) {
      const pages = pack.surfaces
        .filter((surface) => surface.slot === "settings.page")
        .slice()
        .sort((left, right) => settingsDescriptorOrder(left) - settingsDescriptorOrder(right));
      for (const surface of pages) {
        items.push({
          packId: pack.packId,
          packName: pack.name,
          surfaceId: surface.id,
          title: surface.title ?? {},
          ...(surface.icon ? { icon: surface.icon } : {}),
        });
      }
    }
    return items;
  }, [snapshot.packs]);
}
