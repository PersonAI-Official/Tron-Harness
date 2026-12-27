import { useEffect } from "react";

import { CAPABILITY_RESOURCES_CHANGED } from "@/domain/skill/api/skillApi";
import { getCurrentLocale } from "@/i18n";
import { requestApi } from "@/shared/api/httpClient";

import { createCapabilityBridge } from "./bridgeProxy";
import {
  getCapabilityWorkspaceCode,
  readCapabilityAppearance,
} from "./capabilityEnvironment";
import {
  clearCapabilityPageContext,
  resetCapabilityPageContexts,
} from "./capabilityPageContext";
import {
  registerCapabilityCatalogRefresh,
  resetCapabilityCatalog,
  setCapabilityCatalog,
  setCapabilityCatalogError,
  setCapabilityCatalogLoading,
} from "./capabilityUiStore";
import { cancelAllCapabilityDialogs } from "./permissionConsent";
import { startCapabilityPackEventStream } from "./packEvents";
import { installTronUiRuntime } from "./runtimeHost";
import { slotRegistry } from "./slotRegistry";
import type {
  CapabilityPackEvent,
  CapabilitySlotComponent,
  CapabilitySurfaceCatalog,
  CapabilitySurfacePack,
  CapabilityUiContext,
} from "./types";

const REFRESH_DEBOUNCE_MS = 80;
const NAVIGATION_UPDATED_EVENT = "tron:navigation-updated";

export interface CapabilityPluginModule {
  apply?: (
    ctx: CapabilityUiContext,
  ) => void | (() => void) | Promise<void | (() => void)>;
  default?:
    | ((ctx: CapabilityUiContext) => void | (() => void) | Promise<void | (() => void)>)
    | {
      apply?: (
        ctx: CapabilityUiContext,
      ) => void | (() => void) | Promise<void | (() => void)>;
    };
}

interface LoadedPack {
  packId: string;
  digest: string;
  pack: CapabilitySurfacePack;
  ctx: CapabilityUiContext;
  dispose: () => void;
}

type ApplyFunction = (ctx: CapabilityUiContext) => unknown;

function resolveApplyFunction(module: CapabilityPluginModule): ApplyFunction | undefined {
  if (module && typeof module.apply === "function") return module.apply as ApplyFunction;
  const fallback = module?.default;
  if (typeof fallback === "function") return fallback as ApplyFunction;
  if (fallback && typeof fallback === "object" && typeof fallback.apply === "function") {
    return fallback.apply as ApplyFunction;
  }
  return undefined;
}

function capabilityAssetUrl(packId: string, assetPath: string): string {
  if (
    !assetPath
    || assetPath.startsWith("/")
    || assetPath.includes("\\")
    || assetPath.split("/").some((segment) => segment === "" || segment === "." || segment === "..")
  ) {
    throw new Error(`Unsupported capability asset path: ${assetPath}`);
  }
  const encoded = assetPath.split("/").map(encodeURIComponent).join("/");
  return `/api/v1/capabilities/packs/${encodeURIComponent(packId)}/ui/${encoded}`;
}

async function fetchCapabilityAssetText(
  packId: string,
  assetPath: string,
  signal: AbortSignal,
): Promise<string> {
  const response = await fetch(capabilityAssetUrl(packId, assetPath), {
    method: "GET",
    credentials: "include",
    cache: "no-store",
    signal,
    headers: {
      Accept: "text/javascript, text/css, */*",
      "Accept-Language": getCurrentLocale(),
    },
  });
  if (!response.ok) {
    throw new Error(`GET ${assetPath} failed with ${response.status}`);
  }
  return response.text();
}

/**
 * Capability UI lifecycle owner: fetches the surface catalogue, loads native
 * packs through blob-URL dynamic import, injects their CSS, connects one SSE
 * stream per pack, and unloads removed/changed packs LIFO.
 *
 * StrictMode safe: `useCapabilityUiLoader()` mounts/refcounts a singleton; a
 * full cleanup unloads every pack, and the following setup re-fetches.
 */
export class CapabilityUiLoader {
  private mountCount = 0;
  private generation = 0;
  private applied = new Map<string, LoadedPack>();
  private loadOrder: string[] = [];
  private refreshPromise: Promise<void> | null = null;
  private refreshQueued = false;
  private refreshAbort: AbortController | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  /** Monotonic owner token for each pack load attempt (P1-15). */
  private ownerSeq = 0;
  /** packId → owner token of the load currently allowed to mutate registry state. */
  private ownerTokens = new Map<string, number>();
  /** packId → in-flight load controller, aborted on teardown (P1-15). */
  private inflight = new Map<string, { ownerToken: number; controller: AbortController }>();

  private onNavigationUpdated = (): void => {
    this.scheduleRefresh();
  };

  private onResourcesChanged = (): void => {
    this.scheduleRefresh();
  };

  mount = (): (() => void) => {
    installTronUiRuntime();
    this.mountCount += 1;
    if (this.mountCount === 1) {
      this.generation += 1;
      window.addEventListener(NAVIGATION_UPDATED_EVENT, this.onNavigationUpdated);
      window.addEventListener(CAPABILITY_RESOURCES_CHANGED, this.onResourcesChanged);
      this.requestRefresh();
    }
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.mountCount -= 1;
      if (this.mountCount === 0) this.teardown();
    };
  };

  /** Request a catalogue refresh (coalesced while mounted). */
  refresh = (): void => {
    this.requestRefresh();
  };

  private requestRefresh(): void {
    if (this.mountCount === 0) return;
    if (this.refreshPromise) {
      this.refreshQueued = true;
      return;
    }
    const run = this.performRefresh();
    this.refreshPromise = run;
    void run.finally(() => {
      if (this.refreshPromise !== run) return;
      this.refreshPromise = null;
      if (this.refreshQueued) {
        this.refreshQueued = false;
        this.requestRefresh();
      }
    });
  }

  private scheduleRefresh(): void {
    if (this.mountCount === 0) return;
    if (this.refreshTimer !== null) return;
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      this.requestRefresh();
    }, REFRESH_DEBOUNCE_MS);
  }

  private teardown(): void {
    this.generation += 1;
    window.removeEventListener(NAVIGATION_UPDATED_EVENT, this.onNavigationUpdated);
    window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, this.onResourcesChanged);
    this.refreshAbort?.abort();
    this.refreshAbort = null;
    this.refreshQueued = false;
    if (this.refreshTimer !== null) {
      clearTimeout(this.refreshTimer);
      this.refreshTimer = null;
    }
    // Abort every in-flight load (style/entry fetches and their SSE
    // controllers) before unloading committed packs. A late `import()`
    // resolution then sees the generation mismatch and cleans itself up via
    // its owner token instead of touching a newer generation.
    for (const entry of this.inflight.values()) entry.controller.abort();
    this.inflight.clear();
    cancelAllCapabilityDialogs();
    for (const packId of [...this.loadOrder].reverse()) this.unloadPack(packId);
    this.loadOrder = [];
    this.applied.clear();
    this.ownerTokens.clear();
    slotRegistry.reset();
    resetCapabilityPageContexts();
    resetCapabilityCatalog();
  }

  private unloadPack(packId: string): void {
    const loaded = this.applied.get(packId);
    if (loaded) {
      // dispose() removes `applied`/`loadOrder` only if they still point at
      // this instance and drops only this load's slot registrations.
      loaded.dispose();
      return;
    }
    // No committed plugin (failed load or already gone): drop any state still
    // owned by the pack; a newer generation's owner token is left untouched.
    slotRegistry.disposePack(packId);
    const index = this.loadOrder.indexOf(packId);
    if (index >= 0) this.loadOrder.splice(index, 1);
  }

  private async performRefresh(): Promise<void> {
    const generation = this.generation;
    const controller = new AbortController();
    this.refreshAbort = controller;
    try {
      setCapabilityCatalogLoading(true);
      const catalog = await requestApi<CapabilitySurfaceCatalog>(
        "GET /api/v1/capabilities/surfaces",
        { signal: controller.signal },
      );
      if (generation !== this.generation) return;
      const rawPacks = Array.isArray(catalog?.packs) ? catalog.packs : [];
      // Defensive normalisation so optional-array omissions in an older
      // backend payload cannot crash hosts that read `.surfaces`/`.grants`.
      const packs: CapabilitySurfacePack[] = rawPacks
        .filter((pack) => pack && typeof pack.packId === "string" && pack.packId)
        .map((pack) => ({
          ...pack,
          entry: typeof pack.entry === "string" && pack.entry ? pack.entry : null,
          style: typeof pack.style === "string" && pack.style ? pack.style : null,
          surfaces: Array.isArray(pack.surfaces) ? pack.surfaces : [],
          permissions: Array.isArray(pack.permissions) ? pack.permissions : [],
          grants: Array.isArray(pack.grants) ? pack.grants : [],
          agents: Array.isArray(pack.agents) ? pack.agents : [],
        }));
      setCapabilityCatalog(packs);
      await this.reconcile(packs, generation, controller.signal);
    } catch (error) {
      if (generation !== this.generation || controller.signal.aborted) return;
      console.warn("[capability-ui] failed to load capability surface catalogue", error);
      setCapabilityCatalogError(error instanceof Error ? error.message : String(error));
    } finally {
      if (this.refreshAbort === controller) this.refreshAbort = null;
    }
  }

  private async reconcile(
    packs: CapabilitySurfacePack[],
    generation: number,
    signal: AbortSignal,
  ): Promise<void> {
    // Unload removed / inactive / changed packs in reverse load order (LIFO).
    for (const packId of [...this.loadOrder].reverse()) {
      const loaded = this.applied.get(packId);
      if (!loaded) continue;
      const next = packs.find((pack) => pack.packId === packId);
      if (
        !next
        || next.digest !== loaded.digest
        || next.entry !== loaded.pack.entry
        || next.style !== loaded.pack.style
      ) {
        this.unloadPack(packId);
      }
    }
    if (generation !== this.generation) return;

    // Metadata-only refreshes (grants, agents, ordering) keep the plugin alive.
    for (const next of packs) {
      const loaded = this.applied.get(next.packId);
      if (loaded) loaded.pack = next;
    }

    // Load newly added packs sequentially in catalogue order for deterministic
    // registration ordering.
    for (const next of packs) {
      if (generation !== this.generation || signal.aborted) return;
      if (this.applied.has(next.packId)) continue;
      if (!next.entry) continue; // iframe-only packs have no native bundle
      await this.loadPack(next, generation);
    }
  }

  private async loadPack(pack: CapabilitySurfacePack, generation: number): Promise<void> {
    const packId = pack.packId;
    const entry = pack.entry;
    if (!entry || this.applied.has(packId)) return;

    // Every load attempt gets a unique owner token. Registry mutations and
    // teardown are scoped by (packId, ownerToken), so a failed or superseded
    // load (React StrictMode double mount, digest reload race) can never
    // remove a newer generation's slots (P1-15).
    const ownerToken = ++this.ownerSeq;
    this.ownerTokens.set(packId, ownerToken);
    const previousInflight = this.inflight.get(packId);
    if (previousInflight) previousInflight.controller.abort();

    const eventController = new AbortController();
    this.inflight.set(packId, { ownerToken, controller: eventController });
    const disposers: Array<() => void> = [];
    const listeners = new Set<(event: CapabilityPackEvent) => void>();
    let styleElement: HTMLStyleElement | null = null;
    let blobUrl: string | null = null;
    let disposed = false;
    let loaded: LoadedPack | undefined;
    let ctx!: CapabilityUiContext;

    const isCurrent = (): boolean => !disposed
      && generation === this.generation
      && this.ownerTokens.get(packId) === ownerToken;

    const dispose = (): void => {
      if (disposed) return;
      disposed = true;
      eventController.abort();
      if (this.inflight.get(packId)?.ownerToken === ownerToken) this.inflight.delete(packId);
      listeners.clear();
      for (let index = disposers.length - 1; index >= 0; index -= 1) {
        try {
          disposers[index]();
        } catch (error) {
          console.warn(`[capability-ui] dispose callback failed for pack ${packId}`, error);
        }
      }
      disposers.length = 0;
      // Scoped cleanup: only entries/descriptors created by this exact load.
      slotRegistry.disposePack(packId, ownerToken);
      if (styleElement) {
        styleElement.remove();
        styleElement = null;
      }
      if (blobUrl) {
        try {
          URL.revokeObjectURL(blobUrl);
        } catch {
          // Ignore revoke errors.
        }
        blobUrl = null;
      }
      if (this.ownerTokens.get(packId) === ownerToken) {
        this.ownerTokens.delete(packId);
        clearCapabilityPageContext(packId);
      }
      if (loaded && this.applied.get(packId) === loaded) {
        this.applied.delete(packId);
        const orderIndex = this.loadOrder.indexOf(packId);
        if (orderIndex >= 0) this.loadOrder.splice(orderIndex, 1);
      }
    };

    // After disposal the catalogue may already be empty; never fall back to
    // the stale pack snapshot for async plugin work started before unload.
    const bridge = createCapabilityBridge(packId, () => (disposed ? undefined : (loaded?.pack ?? pack)));

    ctx = Object.freeze({
      packId,
      get locale() {
        return getCurrentLocale();
      },
      get appearance() {
        return readCapabilityAppearance();
      },
      get workspaceCode() {
        return getCapabilityWorkspaceCode();
      },
      get packAgents() {
        return loaded?.pack.agents ?? pack.agents ?? [];
      },
      slots: Object.freeze({
        register(surfaceId: string, component: CapabilitySlotComponent) {
          return slotRegistry.register(packId, surfaceId, component, ctx, ownerToken);
        },
      }),
      events: Object.freeze({
        subscribe(listener: (event: CapabilityPackEvent) => void) {
          if (typeof listener !== "function" || disposed) return () => {};
          listeners.add(listener);
          return () => {
            listeners.delete(listener);
          };
        },
      }),
      api: Object.freeze(bridge.api),
      chat: Object.freeze(bridge.chat),
      context: Object.freeze(bridge.context),
      ui: Object.freeze(bridge.ui),
      onDispose(disposeCallback: () => void) {
        if (
          typeof disposeCallback !== "function"
          || disposed
          || !isCurrent()
        ) {
          return () => {};
        }
        disposers.push(disposeCallback);
        return () => {
          const index = disposers.indexOf(disposeCallback);
          if (index >= 0) disposers.splice(index, 1);
        };
      },
    }) as CapabilityUiContext;

    loaded = { packId, digest: pack.digest, pack, ctx, dispose };

    try {
      // Inject the pack stylesheet first so the first plugin render is styled.
      if (pack.style) {
        try {
          const cssText = await fetchCapabilityAssetText(
            packId,
            pack.style,
            eventController.signal,
          );
          if (!isCurrent()) {
            dispose();
            return;
          }
          const style = document.createElement("style");
          style.dataset.capabilityUiPack = packId;
          style.dataset.capabilityUiDigest = pack.digest;
          style.textContent = cssText;
          document.head.appendChild(style);
          styleElement = style;
        } catch (styleError) {
          if (!isCurrent()) {
            dispose();
            return;
          }
          console.warn(`[capability-ui] failed to load style for pack ${packId}`, styleError);
        }
      }

      const source = await fetchCapabilityAssetText(packId, entry, eventController.signal);
      if (!isCurrent()) {
        dispose();
        return;
      }

      const blob = new Blob([source], { type: "text/javascript" });
      blobUrl = URL.createObjectURL(blob);
      let module: CapabilityPluginModule;
      try {
        module = await import(/* @vite-ignore */ blobUrl) as CapabilityPluginModule;
      } finally {
        // P3-11: the module graph is evaluated once `import()` settles; free
        // the blob URL immediately rather than keeping it until pack teardown.
        const createdBlobUrl = blobUrl;
        blobUrl = null;
        if (createdBlobUrl) {
          try {
            URL.revokeObjectURL(createdBlobUrl);
          } catch {
            // Ignore revoke errors.
          }
        }
      }
      if (!isCurrent()) {
        dispose();
        return;
      }
      const applyFunction = resolveApplyFunction(module);
      if (!applyFunction) {
        throw new Error("Capability UI module must export `apply(ctx)`");
      }

      // Descriptors must be registered before apply() so ctx.slots.register can
      // resolve the surface declaration.
      slotRegistry.setPackDescriptors(packId, pack.surfaces, ownerToken);
      const applyResult = await applyFunction(ctx);
      if (typeof applyResult === "function") disposers.push(applyResult as () => void);
      if (!isCurrent()) {
        dispose();
        return;
      }

      this.applied.set(packId, loaded);
      this.loadOrder.push(packId);

      startCapabilityPackEventStream(
        packId,
        (event) => {
          if (disposed) return;
          for (const listener of Array.from(listeners)) {
            try {
              listener(event);
            } catch (error) {
              console.warn(`[capability-ui] event listener failed for pack ${packId}`, error);
            }
          }
          if (event.topic === "pack.invalidated") this.scheduleRefresh();
        },
        eventController.signal,
      );
    } catch (error) {
      if (!eventController.signal.aborted && generation === this.generation) {
        console.warn(`[capability-ui] failed to load capability UI for pack ${packId}`, error);
      }
      dispose();
    }
  }
}

/** The host-wide loader singleton (mounted by `useCapabilityUiLoader`). */
export const capabilityUiLoader = new CapabilityUiLoader();

// `useCapabilityCatalog().refresh` routes to the mounted loader.
registerCapabilityCatalogRefresh(() => capabilityUiLoader.refresh());

/**
 * Mount the capability UI runtime once inside the authenticated app shell.
 * Idempotent / StrictMode safe; cleanup unloads every pack.
 */
export function useCapabilityUiLoader(): void {
  useEffect(() => {
    if (typeof window === "undefined") return;
    return capabilityUiLoader.mount();
  }, []);
}
