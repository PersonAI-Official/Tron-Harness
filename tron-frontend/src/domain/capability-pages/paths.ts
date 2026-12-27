import type { RouteInfo } from "@/domain/capability-ui";

/** Route helpers shared by capability pages, settings and navigation widgets. */

export interface CapabilityWidgetTarget {
  packId: string;
  surfaceId: string;
}

export function capabilityPagePath(packId: string, surfaceId: string) {
  return `/capability-pages/${encodeURIComponent(packId)}/${encodeURIComponent(surfaceId)}`;
}

export function capabilitySettingsPagePath(packId: string, surfaceId: string) {
  return `/settings/capability-pages/${encodeURIComponent(packId)}/${encodeURIComponent(surfaceId)}`;
}

/** Parse a navigation Widget pageCode of the form `pack:<packId>/<surfaceId>`. */
export function parseCapabilityWidgetCode(widgetCode?: string | null): CapabilityWidgetTarget | null {
  if (!widgetCode?.startsWith("pack:")) return null;
  const rest = widgetCode.slice("pack:".length);
  const separator = rest.indexOf("/");
  if (separator <= 0 || separator === rest.length - 1) return null;
  return {
    packId: rest.slice(0, separator),
    surfaceId: rest.slice(separator + 1),
  };
}

/** Pick the best localized string for a capability surface/agent title. */
export function localizeCapabilityText(
  value: Record<string, string> | undefined,
  locale: string | undefined,
): string {
  if (!value) return "";
  const normalized = (locale ?? "").toLowerCase();
  const preferred = normalized.startsWith("zh") ? "zh-CN" : "en-US";
  const fallback = preferred === "zh-CN" ? "en-US" : "zh-CN";
  return value[preferred] || value[fallback] || Object.values(value)[0] || "";
}

/** Build the route info handed to capability slot components. */
export function buildCapabilityRouteInfo(pathname: string, search: string): RouteInfo {
  const params = new URLSearchParams(search);
  let topicCode = params.get("topicCode") ?? undefined;
  if (!topicCode && pathname.startsWith("/topics/")) {
    try {
      topicCode = decodeURIComponent(pathname.slice("/topics/".length));
    } catch {
      topicCode = pathname.slice("/topics/".length);
    }
  }
  return {
    pathname,
    search,
    sessionCode: params.get("sessionCode") ?? undefined,
    taskCode: params.get("taskCode") ?? undefined,
    topicCode,
  };
}
