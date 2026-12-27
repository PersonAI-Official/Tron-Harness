import type { ChatPageContext } from "@tron/chat-core";
import { getCapabilityCatalogSnapshot, getCapabilityPageContext } from "@/domain/capability-ui";

/**
 * The capability page fields the host forwards with chat sends and session
 * creation. The rest of the snapshot (title/path/...) comes from the normal
 * page context provider.
 */
export interface CapabilityPageContextPatch {
  packId?: string;
  surfaceId?: string;
  summary?: string;
  data?: unknown;
  title?: string | null;
  path?: string | null;
  tabTitle?: string | null;
  workspaceCode?: string | null;
  workspaceName?: string | null;
  target?: { key: string; value: string } | null;
}

/** Canonical page metadata the host captures from the visible route/tab. */
const CANONICAL_PAGE_FIELDS = ["title", "path", "tabTitle", "workspaceCode", "workspaceName", "target"] as const;

function text(value: unknown): string | undefined {
  return typeof value === "string" && value.trim() ? value.trim() : undefined;
}

/**
 * Only an active pack's declared `page` surface is a valid PACK_PAGE origin;
 * the backend rejects any other surface id (e.g. the composer chip or a
 * right-panel tab that also publishes page context).
 */
export function isCapabilityPageSurface(packId: unknown, surfaceId: unknown): boolean {
  const pack = typeof packId === "string" ? packId : "";
  const surface = typeof surfaceId === "string" ? surfaceId : "";
  if (!pack || !surface) return false;
  const packEntry = getCapabilityCatalogSnapshot().find((item) => item.packId === pack);
  return Boolean(packEntry?.surfaces.some((item) => item.slot === "page" && item.id === surface));
}

export interface CapabilityPageOrigin {
  packId: string;
  surfaceId: string;
}

function decodePathPart(value: string | undefined): string | undefined {
  if (!value) return undefined;
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/**
 * A host UI send may only establish a `PACK_PAGE` origin from the declared
 * `page` surface on the active `/capability-pages/:packId/:surfaceId` route.
 * Keep-alive hidden pages, right-panel tabs, widgets and composer chips do not
 * get an origin from their page context, however long that context lingers.
 */
export function capabilityPageOriginFromPathname(pathname: string): CapabilityPageOrigin | null {
  const match = /^\/capability-pages\/([^/]+)\/([^/]+)\/?$/u.exec(pathname);
  const packId = decodePathPart(match?.[1]);
  const surfaceId = decodePathPart(match?.[2]);
  if (!packId || !surfaceId || !isCapabilityPageSurface(packId, surfaceId)) return null;
  return { packId, surfaceId };
}

function emptyPageContext(): ChatPageContext {
  return {
    title: null,
    path: null,
    tabTitle: null,
    workspaceCode: null,
    workspaceName: null,
    target: null,
  };
}

/** Latest-wins merge that ignores undefined values (null is a real override). */
export function mergeCapabilityPatches(
  ...patches: Array<CapabilityPageContextPatch | null | undefined>
): CapabilityPageContextPatch | null {
  const merged: CapabilityPageContextPatch = {};
  let changed = false;
  for (const patch of patches) {
    if (!patch) continue;
    for (const key of Object.keys(patch) as Array<keyof CapabilityPageContextPatch>) {
      const value = patch[key];
      if (value !== undefined) {
        (merged as Record<string, unknown>)[key] = value;
        changed = true;
      }
    }
  }
  return changed ? merged : null;
}

/** Overlay a capability patch on the page-context snapshot sent with a message. */
export function mergeCapabilityContext(
  base: ChatPageContext | null | undefined,
  patch: CapabilityPageContextPatch | null | undefined,
): ChatPageContext | null {
  if (!patch || !Object.keys(patch).length) return base ?? null;
  const next = base ? { ...base } : emptyPageContext();
  const target = next as unknown as Record<string, unknown>;
  for (const key of Object.keys(patch) as Array<keyof CapabilityPageContextPatch>) {
    const value = patch[key];
    if (value !== undefined) target[key] = value;
  }
  return next;
}

/**
 * Translate a `tron:capability-attach-context` detail into a page-context
 * patch. The kernel dispatches `{ packId, surfaceId?, context }`; `context` is
 * exactly what the plugin passed to `ctx.chat.attachContext`.
 *
 * Attached context is transient payload only: it never establishes a
 * `PACK_PAGE` origin. Pack/surface identity comes from the active capability
 * page route or an existing `PACK_PAGE` session when the message is composed.
 */
export function capabilityPatchFromAttachEvent(detail: unknown): CapabilityPageContextPatch | null {
  if (!detail || typeof detail !== "object") return null;
  const payload = detail as Record<string, unknown>;
  const rawContext = payload.context;
  const context = rawContext && typeof rawContext === "object" && !Array.isArray(rawContext)
    ? rawContext as Record<string, unknown>
    : null;
  if (!context) return null;

  const patch: CapabilityPageContextPatch = {};
  const summary = text(context.summary);
  if (summary) patch.summary = summary;
  if (context.data !== undefined) patch.data = context.data;

  // Standard page-context fields are forwarded only when the plugin supplies
  // a well-formed value.
  for (const key of ["title", "path", "tabTitle", "workspaceCode", "workspaceName"] as const) {
    const value = text(context[key]);
    if (value) patch[key] = value;
  }
  const target = context.target;
  if (target && typeof target === "object") {
    const candidate = target as Record<string, unknown>;
    const key = text(candidate.key);
    const value = text(candidate.value);
    if (key && value) patch.target = { key, value };
  }

  // Arbitrary plugin context without `summary`/`data` is still preserved as
  // the business payload of the page context.
  if (patch.summary === undefined && patch.data === undefined) {
    patch.data = context;
  }
  return Object.keys(patch).length ? patch : null;
}

/** Page context snapshot exposed by mounted capability plugin UIs. */
export function currentCapabilityPageContext(): CapabilityPageContextPatch | null {
  let context: ReturnType<typeof getCapabilityPageContext> = null;
  try {
    context = getCapabilityPageContext();
  } catch {
    return null;
  }
  if (!context) return null;
  const patch: CapabilityPageContextPatch = {};
  if (context.packId && context.surfaceId && isCapabilityPageSurface(context.packId, context.surfaceId)) {
    patch.packId = context.packId;
    patch.surfaceId = context.surfaceId;
  }
  if (context.summary !== undefined && context.summary !== null) patch.summary = context.summary;
  if (context.data !== undefined) patch.data = context.data;
  if (context.title) patch.title = context.title;
  if (context.path) patch.path = context.path;
  if (context.tabTitle) patch.tabTitle = context.tabTitle;
  if (context.workspaceCode) patch.workspaceCode = context.workspaceCode;
  if (context.workspaceName) patch.workspaceName = context.workspaceName;
  if (context.target) patch.target = context.target;
  return Object.keys(patch).length ? patch : null;
}

/**
 * Capability page-context patch appropriate for the current route.
 *
 * Payload (`summary`/`data`) comes from every mounted capability surface, but
 * canonical page metadata (pack/surface identity, title, path, tab title,
 * workspace, target) is taken only from the declared `page` surface whose
 * route is active. A hidden keep-alive page or another pack's surface cannot
 * overwrite those fields.
 */
export function capabilityPatchForRoute(pathname: string): CapabilityPageContextPatch | null {
  const origin = capabilityPageOriginFromPathname(pathname);
  const globalPatch = currentCapabilityPageContext();
  const patch: CapabilityPageContextPatch = {};
  if (globalPatch) {
    if (globalPatch.summary !== undefined) patch.summary = globalPatch.summary;
    if (globalPatch.data !== undefined) patch.data = globalPatch.data;
    const routeOwnsContext = Boolean(
      origin
      && globalPatch.packId === origin.packId
      && globalPatch.surfaceId === origin.surfaceId,
    );
    if (routeOwnsContext) {
      for (const field of CANONICAL_PAGE_FIELDS) {
        const value = globalPatch[field];
        if (value !== undefined) {
          (patch as unknown as Record<string, unknown>)[field] = value;
        }
      }
    }
  }
  if (origin) {
    patch.packId = origin.packId;
    patch.surfaceId = origin.surfaceId;
  }
  return Object.keys(patch).length ? patch : null;
}

export interface ComposerCapabilityContextOptions {
  /** Pathname of the tab/window that owns the composer. */
  pathname: string;
  /** Page snapshot the host already captured for this send. */
  base?: ChatPageContext | null;
  /** Transient context attached by this window's `chat.composer.action`. */
  attached?: CapabilityPageContextPatch | null;
}

/**
 * Build the page-context snapshot a host chat window actually sends.
 *
 * - The `PACK_PAGE` origin comes from the host snapshot (existing session or
 *   active route) or from the active `/capability-pages/:packId/:surfaceId`
 *   route. It is never taken from background/keep-alive surfaces or attached
 *   payload.
 * - Canonical page metadata already captured by the host (title, path, tab
 *   title, workspace, target) is never overwritten by capability state.
 * - `summary`/`data` come from the mounted capability context (`capabilityPatchForRoute`)
 *   and the window-local transient attached context (attached wins).
 *
 * Returns `null` when the host snapshot needs no capability change.
 */
export function composeComposerCapabilityContext({
  pathname,
  base,
  attached,
}: ComposerCapabilityContextOptions): ChatPageContext | null {
  const routePatch = capabilityPatchForRoute(pathname);
  const attachedPatch = attached ? { ...attached } : null;
  if (attachedPatch) {
    delete attachedPatch.packId;
    delete attachedPatch.surfaceId;
  }

  let result: ChatPageContext | null = base ? { ...base } : null;
  let changed = false;

  const apply = (patch: CapabilityPageContextPatch | null | undefined) => {
    if (!patch) return;
    for (const key of Object.keys(patch) as Array<keyof CapabilityPageContextPatch>) {
      if (key === "packId" || key === "surfaceId") continue;
      const value = patch[key];
      if (value === undefined) continue;
      if (!result) {
        result = emptyPageContext();
        changed = true;
      }
      const record = result as unknown as Record<string, unknown>;
      const canonical = (CANONICAL_PAGE_FIELDS as readonly string[]).includes(key);
      if (canonical && record[key] !== null && record[key] !== undefined) {
        // The host captured this canonical route/page field first; keep it.
        continue;
      }
      if (record[key] !== value) {
        record[key] = value;
        changed = true;
      }
    }
  };

  apply(routePatch);
  apply(attachedPatch);

  // Origin: the host snapshot (active route or an existing PACK_PAGE session)
  // wins; otherwise only the current capability-page route may establish it.
  // Neither a background/keep-alive context nor attached payload can invent it.
  if (!(base?.packId && base?.surfaceId)) {
    const origin = capabilityPageOriginFromPathname(pathname);
    if (origin) {
      if (!result) {
        result = emptyPageContext();
        changed = true;
      }
      if (result.packId !== origin.packId || result.surfaceId !== origin.surfaceId) {
        result.packId = origin.packId;
        result.surfaceId = origin.surfaceId;
        changed = true;
      }
    }
  }

  return changed ? result : null;
}

/** Context captured when a capability-originated session is created, so its
 * follow-up messages keep the same business payload. */
const sessionContexts = new Map<string, CapabilityPageContextPatch>();

export function rememberSessionCapabilityContext(
  sessionCode: string,
  patch: CapabilityPageContextPatch | null | undefined,
): void {
  if (!sessionCode || !patch) return;
  sessionContexts.set(sessionCode, patch);
}

export function getSessionCapabilityContext(sessionCode: string | null | undefined): CapabilityPageContextPatch | null {
  return sessionCode ? sessionContexts.get(sessionCode) ?? null : null;
}

export function packPageOriginFrom(
  context: Pick<CapabilityPageContextPatch, "packId" | "surfaceId"> | null | undefined,
): { sourceType: "PACK_PAGE"; sourceCode: string } | null {
  if (!context?.packId || !context.surfaceId) return null;
  return { sourceType: "PACK_PAGE", sourceCode: `${context.packId}/${context.surfaceId}` };
}

/**
 * Rebuild the capability page identity carried by a PACK_PAGE session's
 * `sourceCode` (`"{packId}/{surfaceId}"`) so follow-up messages keep it.
 */
export function pageContextFromPackPageSession(session: {
  sourceType?: string | null;
  sourceCode?: string | null;
  workspaceCode?: string | null;
} | null | undefined): ChatPageContext | null {
  if (!session || session.sourceType?.toUpperCase() !== "PACK_PAGE" || !session.sourceCode) return null;
  const separator = session.sourceCode.indexOf("/");
  if (separator <= 0 || separator === session.sourceCode.length - 1) return null;
  return {
    ...emptyPageContext(),
    workspaceCode: session.workspaceCode ?? null,
    packId: session.sourceCode.slice(0, separator),
    surfaceId: session.sourceCode.slice(separator + 1),
  };
}
