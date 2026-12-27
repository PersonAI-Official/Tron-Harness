import type { ReactNode } from "react";

import {
  CapabilityIframePage,
  SlotOutlet,
  type CapabilitySlotName,
  type CapabilitySurfaceMode,
  type RouteInfo,
} from "@/domain/capability-ui";

/** Slot names that can be routed as a standalone capability page. */
export type CapabilityPageSlotName = Extract<CapabilitySlotName, "page" | "settings.page">;

/** Everything a surface renderer needs to mount a routed capability surface. */
export interface CapabilitySurfaceRenderContext {
  packId: string;
  surfaceId: string;
  slotName: CapabilityPageSlotName;
  title: Record<string, string>;
  route: RouteInfo;
  active: boolean;
}

/**
 * Declarative renderer descriptor for one `surface.mode`. `render` mounts the
 * surface body and the label fields describe the mode on the pack detail page.
 * Adding a new rendering mode (e.g. `webcomponent` / `a2ui`) only needs a new
 * entry here plus its `CapabilitySurfaceMode` member — no host page branches.
 */
export interface CapabilitySurfaceRendererConfig {
  /** i18n key for the mode badge shown on the pack detail page. */
  labelKey: string;
  /** Badge variant that distinguishes this rendering mode in listings. */
  badgeVariant: "secondary" | "warning";
  /** Renders the routed surface body. */
  render: (context: CapabilitySurfaceRenderContext) => ReactNode;
}

export const SURFACE_RENDERERS: Record<CapabilitySurfaceMode, CapabilitySurfaceRendererConfig> = {
  native: {
    labelKey: "capability:packDetail.surfaceMode",
    badgeVariant: "secondary",
    render: ({ active, packId, route, slotName, surfaceId }) => (
      <SlotOutlet
        active={active}
        className="min-h-0 min-w-0 flex-1"
        name={slotName}
        packId={packId}
        route={route}
        surfaceId={surfaceId}
      />
    ),
  },
  iframe: {
    labelKey: "capability:packDetail.surfaceMode",
    badgeVariant: "warning",
    render: ({ packId, surfaceId, title }) => (
      <CapabilityIframePage
        className="min-h-80 w-full flex-1"
        packId={packId}
        surfaceId={surfaceId}
        title={title}
      />
    ),
  },
};

/** Look up the renderer for a surface (`native` when `mode` is omitted). */
export function resolveCapabilitySurfaceRenderer(
  mode: CapabilitySurfaceMode | undefined,
): CapabilitySurfaceRendererConfig {
  return SURFACE_RENDERERS[mode ?? "native"] ?? SURFACE_RENDERERS.native;
}
