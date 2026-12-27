import type {
  ComponentType,
  CSSProperties,
  ReactNode,
} from "react";

/** The eleven native capability surface slots declared in `tron/surfaces.json`. */
export const CAPABILITY_SLOT_NAMES = [
  "page",
  "sidebar.widget",
  "topbar.action",
  "right-panel.tab",
  "bottom-panel.tab",
  "shell.overlay",
  "workspace.home",
  "settings.page",
  "chat.composer.action",
  "chat.tool-card",
  "chat.message.action",
] as const;

export type CapabilitySlotName = (typeof CAPABILITY_SLOT_NAMES)[number];

/** How a slot combines registrations. */
export type CapabilitySlotMode = "list" | "keyed" | "chain" | "single";

export function isCapabilitySlotName(value: unknown): value is CapabilitySlotName {
  return typeof value === "string"
    && (CAPABILITY_SLOT_NAMES as readonly string[]).includes(value);
}

export type CapabilitySurfaceMode = "native" | "iframe";

/** One surface entry from GET /api/v1/capabilities/surfaces. */
export interface CapabilitySurfaceDescriptor {
  id: string;
  slot: CapabilitySlotName;
  mode?: CapabilitySurfaceMode;
  title: Record<string, string>;
  icon?: string;
  order?: number;
  keepAlive?: boolean;
  matchTools?: string[];
  messageRoles?: Array<"user" | "assistant"> | string[];
  scopes?: string[];
  placement?: "actions" | "addon";
  /** Pack-relative iframe entry (only for `mode: "iframe"` surfaces). */
  entry?: string;
}

/** A pack-owned internal agent from `tron/agents.json` (final namespaced code). */
export interface CapabilityPackAgentInfo {
  code: string;
  name?: string | Record<string, string>;
  description?: string | Record<string, string>;
  groupName?: string | null;
  rolePrompt?: string;
  bindPackTools?: boolean;
  bindPackMcp?: boolean;
  bindPackSkills?: boolean;
  [key: string]: unknown;
}

export interface CapabilitySurfacePack {
  packId: string;
  name: string;
  version: string;
  digest: string;
  /** Pack-relative native entry, e.g. `ui/client.js`. Null for iframe-only packs. */
  entry: string | null;
  style: string | null;
  surfaces: CapabilitySurfaceDescriptor[];
  permissions: string[];
  /** Currently granted `host.*` permissions. */
  grants: string[];
  agents: CapabilityPackAgentInfo[];
}

export interface CapabilitySurfaceCatalog {
  packs: CapabilitySurfacePack[];
}

/** Pack-relative asset bundle returned for a `mode: "iframe"` surface. */
export interface CapabilityIframeBundle {
  packId: string;
  version: string;
  digest: string;
  surfaceId: string;
  title: Record<string, string>;
  /** Pack-relative entry, e.g. `ui/details.html`. */
  entry: string;
  /** Base64 encoded assets keyed by pack-relative path. */
  assets: Record<string, string>;
}

export interface CapabilityPackPermissions {
  packId: string;
  declared: string[];
  grants: Array<{ permission: string; granted: boolean }>;
}

/** Event pushed by GET /api/v1/capabilities/packs/{id}/events. */
export interface CapabilityPackEvent {
  packId: string;
  topic: string;
  toolName?: string;
  callName?: string;
  ok?: boolean;
  timestamp?: string;
  data?: unknown;
  [key: string]: unknown;
}

/** Minimal page metadata passed down to capability slot components. */
export interface RouteInfo {
  pathname: string;
  search: string;
  sessionCode?: string;
  taskCode?: string;
  topicCode?: string;
}

export interface CapabilityToolResult {
  toolName: string;
  /** Backend `tool.descriptor.id` (e.g. `tron.pomodoro_start`), when known. */
  toolId?: string;
  callName?: string;
  args: unknown;
  result: string;
  message?: unknown;
  toolCallId?: string;
  /** True when the tool call failed. */
  isError?: boolean;
  /** Raw tool-call status (`Completed` | `Failed` | `Running` ...). */
  status?: string;
}

/**
 * Capability page context contributed by a mounted surface. Matches the
 * optional new fields of the host AgentPageContext plus the existing fields.
 */
export interface CapabilityPageContext {
  packId?: string;
  surfaceId?: string;
  summary?: string;
  data?: unknown;
  title?: string;
  path?: string;
  tabTitle?: string;
  workspaceCode?: string;
  workspaceName?: string;
  target?: { key: string; value: string };
}

/** Initialisation accepted by `ctx.api.request` / `ctx.api.stream`. */
export interface CapabilityApiInit {
  method?: string;
  body?: unknown;
  headers?: HeadersInit;
  signal?: AbortSignal;
  /** Extra query parameters merged over any query already in `path`. */
  query?: Record<string, string | number | boolean | null | undefined>;
  cache?: RequestCache;
  keepalive?: boolean;
}

export type CapabilityUiToastTone = "info" | "success" | "warning" | "error";

export interface CapabilityUiToastOptions {
  tone?: CapabilityUiToastTone;
}

export interface CapabilityUiConfirmOptions {
  title?: string;
  confirmLabel?: string;
  cancelLabel?: string;
}

/** Props of the kernel supplied `FloatingPanelFrame` component. */
export interface FloatingPanelFrameProps {
  title?: ReactNode;
  icon?: ReactNode;
  children?: ReactNode;
  headerActions?: ReactNode;
  /** Persists `{ x, y, width, height }` in localStorage under this key. */
  storageKey?: string;
  defaultPosition?: { x: number; y: number };
  defaultSize?: { width: number; height: number };
  minWidth?: number;
  minHeight?: number;
  maxWidth?: number;
  maxHeight?: number;
  resizable?: boolean;
  draggable?: boolean;
  onClose?: () => void;
  className?: string;
  style?: CSSProperties;
  ariaLabel?: string;
  zIndex?: number;
}

/** The `ctx` object handed to a capability plugin's `apply(ctx)`. */
export interface CapabilityUiContext {
  packId: string;
  readonly locale: string;
  readonly appearance: "light" | "dark";
  readonly workspaceCode: string | null;
  packAgents: CapabilityPackAgentInfo[];
  slots: {
    register(surfaceId: string, component: CapabilitySlotComponent): () => void;
  };
  events: {
    subscribe(listener: (event: CapabilityPackEvent) => void): () => void;
  };
  api: {
    request<T = unknown>(path: string, init?: CapabilityApiInit): Promise<T>;
    stream(path: string, init?: CapabilityApiInit): Promise<Response>;
  };
  chat: {
    openSession(sessionCode: string): void;
    openAssistant(options?: { prefill?: string; autoSend?: boolean }): void;
    insertDraft(text: string, mode?: "append" | "replace"): void;
    attachContext(context: Record<string, unknown>): void;
  };
  context: {
    setPageContext(context: CapabilityPageContext | null): void;
  };
  ui: {
    toast(message: string, options?: CapabilityUiToastOptions): void;
    confirm(message: string, options?: CapabilityUiConfirmOptions): Promise<boolean>;
    navigate(path: string): void;
    FloatingPanelFrame: ComponentType<FloatingPanelFrameProps>;
  };
  onDispose(dispose: () => void): () => void;
}

/** Props every registered slot component receives. */
export interface CapabilitySlotProps {
  ctx: CapabilityUiContext;
  surface: CapabilitySurfaceDescriptor;
  locale: string;
  appearance: "light" | "dark";
  workspaceCode: string | null;
  active?: boolean;
  scope?: string;
  route?: RouteInfo;
  /** ChatMessage for `chat.message.action`. */
  message?: unknown;
  /** Tool result for `chat.tool-card`. */
  toolResult?: CapabilityToolResult;
}

export type CapabilitySlotComponent = ComponentType<CapabilitySlotProps>;

/** A registered slot instance. */
export interface CapabilitySlotEntry {
  packId: string;
  surfaceId: string;
  slot: CapabilitySlotName;
  order?: number;
  title?: Record<string, string>;
  icon?: string;
  matchTools?: string[];
  messageRoles?: string[];
  scopes?: string[];
  placement?: "actions" | "addon";
  component: CapabilitySlotComponent;
  /** The owning pack context (used to build `CapabilitySlotProps`). */
  ctx: CapabilityUiContext;
  /** Full declared descriptor (includes mode/keepAlive/entry beyond entry fields). */
  descriptor?: CapabilitySurfaceDescriptor;
  /** Monotonic registration sequence; tie-breaker after `order`. */
  sequence: number;
  /** Loader generation that registered this entry (stale cleanup guard). */
  ownerToken?: number;
}

/** A request for a `host.*` permission raised by the bridge. */
export interface CapabilityConsentRequest {
  id: number;
  packId: string;
  packName: string;
  permission: string;
}

export interface CapabilityConfirmRequest {
  id: number;
  message: string;
  options: CapabilityUiConfirmOptions;
}

export type CapabilityAppearance = "light" | "dark";

export type CapabilityPortableError = {
  name: string;
  message: string;
  code?: string;
  status?: number;
  data?: unknown;
  permission?: string;
};

export type CapabilityIframeContext = {
  packId: string;
  surfaceId: string;
  /** Legacy alias kept for existing iframe page scripts (`context.pageId`). */
  pageId?: string;
  locale: string;
  appearance: CapabilityAppearance;
  tokens: Record<string, string>;
};
