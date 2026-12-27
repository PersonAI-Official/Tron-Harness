import { useSyncExternalStore } from "react";

import { getCurrentLocale, i18n } from "@/i18n";

import type {
  CapabilityConfirmRequest,
  CapabilityConsentRequest,
  CapabilityUiConfirmOptions,
} from "./types";

/**
 * Whether a permission is gated by explicit user consent (`host.*`) rather
 * than only by a manifest declaration (`agent.read`, `tools.call`,
 * `backend.call`). Single source of truth for the consent boundary (R2 low #4).
 */
export function isConsentGatedPermission(permission: string): boolean {
  return typeof permission === "string" && permission.startsWith("host.");
}

/* -------------------------------------------------------------------------- */
/* Consent requests (host.* permissions)                                      */
/* -------------------------------------------------------------------------- */

interface ConsentStoreState {
  pending: CapabilityConsentRequest[];
}

let consentState: ConsentStoreState = { pending: [] };
const consentListeners = new Set<() => void>();
/**
 * One entry per pending prompt: id -> every caller waiting on that prompt.
 * Concurrent requests for the same pack+permission are coalesced into a
 * single dialog (all waiters resolve together), so a host permission prompt
 * is not shown twice when two surfaces ask at once.
 */
const consentWaiters = new Map<number, Array<(granted: boolean) => void>>();
const activeConsentKeys = new Map<string, number>();
let nextConsentId = 1;

function emitConsent(): void {
  for (const listener of Array.from(consentListeners)) {
    try {
      listener();
    } catch (error) {
      console.warn("[capability-ui] consent listener failed", error);
    }
  }
}

export function subscribeCapabilityConsent(listener: () => void): () => void {
  consentListeners.add(listener);
  return () => {
    consentListeners.delete(listener);
  };
}

export function getCapabilityConsentState(): ConsentStoreState {
  return consentState;
}

export function useCapabilityConsentRequest(): CapabilityConsentRequest | null {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityConsent,
    getCapabilityConsentState,
    getCapabilityConsentState,
  );
  return snapshot.pending[0] ?? null;
}

/**
 * Ask the user to grant a declared `host.*` permission. Resolves `true` after
 * the native dialog's "allow" action, `false` when denied or dismissed.
 */
export function requestCapabilityPermission(input: {
  packId: string;
  packName?: string;
  permission: string;
}): Promise<boolean> {
  if (typeof window === "undefined") return Promise.resolve(false);
  const key = `${input.packId}\u0000${input.permission}`;
  const existingId = activeConsentKeys.get(key);
  if (existingId !== undefined) {
    // Already prompting for this pack + permission: share that prompt.
    return new Promise<boolean>((resolve) => {
      const waiters = consentWaiters.get(existingId) ?? [];
      waiters.push(resolve);
      consentWaiters.set(existingId, waiters);
    });
  }
  ensureCapabilityDialogMounted();
  return new Promise<boolean>((resolve) => {
    const id = nextConsentId++;
    activeConsentKeys.set(key, id);
    consentWaiters.set(id, [resolve]);
    consentState = {
      pending: [
        ...consentState.pending,
        {
          id,
          packId: input.packId,
          packName: input.packName || input.packId,
          permission: input.permission,
        },
      ],
    };
    emitConsent();
  });
}

export function resolveCapabilityPermission(id: number, granted: boolean): void {
  const request = consentState.pending.find((item) => item.id === id);
  if (!request) return;
  consentState = { pending: consentState.pending.filter((item) => item.id !== id) };
  emitConsent();
  for (const [key, value] of Array.from(activeConsentKeys)) {
    if (value === id) activeConsentKeys.delete(key);
  }
  const waiters = consentWaiters.get(id) ?? [];
  consentWaiters.delete(id);
  for (const resolve of waiters) resolve(granted);
}

/* -------------------------------------------------------------------------- */
/* Confirm requests (`ctx.ui.confirm`)                                        */
/* -------------------------------------------------------------------------- */

interface ConfirmStoreState {
  pending: CapabilityConfirmRequest[];
}

let confirmState: ConfirmStoreState = { pending: [] };
const confirmListeners = new Set<() => void>();
const confirmResolvers = new Map<number, (confirmed: boolean) => void>();
let nextConfirmId = 1;

function emitConfirm(): void {
  for (const listener of Array.from(confirmListeners)) {
    try {
      listener();
    } catch (error) {
      console.warn("[capability-ui] confirm listener failed", error);
    }
  }
}

export function subscribeCapabilityConfirm(listener: () => void): () => void {
  confirmListeners.add(listener);
  return () => {
    confirmListeners.delete(listener);
  };
}

export function getCapabilityConfirmState(): ConfirmStoreState {
  return confirmState;
}

export function useCapabilityConfirmRequest(): CapabilityConfirmRequest | null {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityConfirm,
    getCapabilityConfirmState,
    getCapabilityConfirmState,
  );
  return snapshot.pending[0] ?? null;
}

export function requestCapabilityConfirm(
  message: string,
  options?: CapabilityUiConfirmOptions,
): Promise<boolean> {
  if (typeof window === "undefined") return Promise.resolve(false);
  ensureCapabilityDialogMounted();
  return new Promise<boolean>((resolve) => {
    const id = nextConfirmId++;
    confirmResolvers.set(id, resolve);
    confirmState = {
      pending: [
        ...confirmState.pending,
        { id, message: typeof message === "string" ? message : String(message), options: options ?? {} },
      ],
    };
    emitConfirm();
  });
}

export function resolveCapabilityConfirm(id: number, confirmed: boolean): void {
  const request = confirmState.pending.find((item) => item.id === id);
  if (!request) return;
  confirmState = { pending: confirmState.pending.filter((item) => item.id !== id) };
  emitConfirm();
  const resolve = confirmResolvers.get(id);
  confirmResolvers.delete(id);
  resolve?.(confirmed);
}

/* -------------------------------------------------------------------------- */
/* Dialog host tracking + auto-mount fallback                                 */
/* -------------------------------------------------------------------------- */

interface DialogHostState {
  manual: number;
  auto: number;
}

let manualDialogHosts = 0;
let autoDialogHosts = 0;
let dialogHostState: DialogHostState = { manual: 0, auto: 0 };
const dialogHostListeners = new Set<() => void>();
let autoMountHandler: (() => void) | null = null;

function emitDialogHosts(): void {
  for (const listener of Array.from(dialogHostListeners)) {
    try {
      listener();
    } catch (error) {
      console.warn("[capability-ui] dialog host listener failed", error);
    }
  }
}

/** Registered by SurfacePermissionConsentDialog on module evaluation. */
export function setCapabilityDialogAutoMount(handler: (() => void) | null): void {
  autoMountHandler = handler;
}

/** Track a mounted dialog host; `auto` marks the kernel's fallback root. */
export function registerCapabilityDialogHost(auto = false): () => void {
  if (auto) autoDialogHosts += 1;
  else manualDialogHosts += 1;
  dialogHostState = { manual: manualDialogHosts, auto: autoDialogHosts };
  emitDialogHosts();
  let active = true;
  return () => {
    if (!active) return;
    active = false;
    if (auto) autoDialogHosts = Math.max(0, autoDialogHosts - 1);
    else manualDialogHosts = Math.max(0, manualDialogHosts - 1);
    dialogHostState = { manual: manualDialogHosts, auto: autoDialogHosts };
    emitDialogHosts();
  };
}

export function subscribeCapabilityDialogHosts(listener: () => void): () => void {
  dialogHostListeners.add(listener);
  return () => {
    dialogHostListeners.delete(listener);
  };
}

export function getCapabilityDialogHostState(): DialogHostState {
  return dialogHostState;
}

/**
 * Whether a dialog instance should render. The auto-mounted fallback instance
 * steps aside as soon as the host mounts its own `<SurfacePermissionConsentDialog />`.
 */
export function useCapabilityDialogActive(auto: boolean): boolean {
  const snapshot = useSyncExternalStore(
    subscribeCapabilityDialogHosts,
    getCapabilityDialogHostState,
    getCapabilityDialogHostState,
  );
  return auto ? snapshot.manual === 0 : true;
}

/** Ensure at least one dialog host exists, mounting the kernel fallback if needed. */
export function ensureCapabilityDialogMounted(): void {
  if (typeof window === "undefined") return;
  if (manualDialogHosts === 0 && autoDialogHosts === 0) autoMountHandler?.();
}

/** Deny/dismiss every pending dialog (loader teardown or sign-out). */
export function cancelAllCapabilityDialogs(): void {
  const consent = consentState.pending;
  const confirm = confirmState.pending;
  if (consent.length > 0) {
    consentState = { pending: [] };
    emitConsent();
    activeConsentKeys.clear();
    const waiters = Array.from(consentWaiters.values()).flat();
    consentWaiters.clear();
    for (const resolve of waiters) resolve(false);
  }
  if (confirm.length > 0) {
    confirmState = { pending: [] };
    emitConfirm();
    for (const request of confirm) {
      const resolve = confirmResolvers.get(request.id);
      confirmResolvers.delete(request.id);
      resolve?.(false);
    }
  }
}

/* -------------------------------------------------------------------------- */
/* Human wording for permission ids                                           */
/* -------------------------------------------------------------------------- */

/**
 * Localised human wording for a permission id, e.g. `host.tasks.read`. Dotted
 * permission ids are looked up as a flat resource object so i18next's key
 * separator does not split them.
 */
export function getCapabilityPermissionLabel(permission: string, locale?: string): string {
  const language = locale ?? getCurrentLocale();
  const read = (lng: string): string | undefined => {
    try {
      const table = i18n.getResource(lng, "capability", "permission.permissions") as
        | Record<string, unknown>
        | undefined;
      const value = table?.[permission];
      return typeof value === "string" ? value : undefined;
    } catch {
      return undefined;
    }
  };
  return read(language) ?? read("en-US") ?? permission;
}
