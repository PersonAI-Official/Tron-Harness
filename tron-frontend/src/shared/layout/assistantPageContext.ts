import { matchRoutes } from "react-router";
import { createContext, useContext } from "react";
import type { ChatPageContext } from "@tron/chat-core";
import {
  getCapabilityPageContext,
  getCapabilityPageContextForPack,
} from "@/domain/capability-ui";
import { capabilityPageOriginFromPathname } from "@/domain/chat/capabilityPageContext";
import { appRoutes } from "@/router/routes";
import type { TabItem } from "@/store/tabStore";

export const AssistantPageContext = createContext<() => ChatPageContext | null>(() => null);

export function useAssistantPageContext() {
  return useContext(AssistantPageContext);
}

const routes = appRoutes.map((route) => ({
  path: route.route.split("?")[0],
  handle: route,
}));
const encoder = new TextEncoder();

function compact(value: string | null | undefined, limit: number): string | null {
  const text = Array.from(value?.replace(/\s+/gu, " ").trim() ?? "").slice(0, limit).join("");
  return text || null;
}

/** Called on submission, never on navigation or on queue drain. No page contents are read. */
export function captureAssistantPageContext({
  pathname, search, tab, workspaceCode, workspaceName, t,
}: {
  pathname: string;
  search: string;
  tab: TabItem | undefined;
  workspaceCode: string | null;
  workspaceName: string | null;
  t: (key: string) => string;
}): ChatPageContext {
  const match = matchRoutes(routes, { pathname })?.at(-1);
  const route = match?.route.handle;
  const title = compact(route?.titleTranslationKey ? t(route.titleTranslationKey) : route?.title, 80);
  // A hidden/default tab or a tab from a different route is not the visible page.
  const visibleTab = tab && !tab.hide && tab.path.split("#")[0] === `${pathname}${search}` ? tab : null;
  const tabTitle = compact(visibleTab?.titleTranslationKey ? t(visibleTab.titleTranslationKey) : visibleTab?.title, 80);
  const locator = route?.pageContextTarget;
  const targetValue = compact(locator?.source === "path"
    ? match?.params[locator.parameter]
    : locator ? new URLSearchParams(search).get(locator.parameter) : null, 128);
  type CapabilityAwarePageContext = ChatPageContext & {
    packId?: string | null;
    surfaceId?: string | null;
    summary?: string | null;
    data?: unknown;
  };
  const snapshot: CapabilityAwarePageContext = {
    title,
    path: compact(pathname.split(/[?#]/u)[0], 160),
    tabTitle: tabTitle !== title ? tabTitle : null,
    workspaceCode: compact(workspaceCode, 128),
    workspaceName: compact(workspaceName, 80),
    target: locator && targetValue ? { key: locator.parameter, value: targetValue } : null,
  };
  // Capability surfaces contribute their own context (set through
  // ctx.context.setPageContext). Only a declared `page` surface on the active
  // `/capability-pages/:packId/:surfaceId` route is a valid PACK_PAGE origin:
  // settings pages and widget/tab contexts keep summary/data but never carry
  // packId/surfaceId, because the backend rejects non-page surface ids.
  const capabilityContext = getCapabilityPageContext();
  const routeOrigin = capabilityPageOriginFromPathname(pathname);
  const originPackId = routeOrigin?.packId;
  const originSurfaceId = routeOrigin?.surfaceId;
  // Canonical page metadata comes only from the context published by the
  // route's own pack+surface, never from a merged cross-pack snapshot (P2-15).
  const routeContext = originPackId ? getCapabilityPageContextForPack(originPackId) : null;
  const routeContextSurface = routeContext?.surfaceId;
  const routePageContext = routeContext && (
    routeContextSurface === undefined
    || routeContextSurface === null
    || routeContextSurface === originSurfaceId
  ) ? routeContext : null;
  const hasCapabilityContext = Boolean(capabilityContext || originPackId);
  // Only the active page surface may replace canonical page metadata (title,
  // path, tab title, workspace, target). Other surfaces contribute summary/data.
  if (routePageContext) {
    for (const key of ["title", "path", "tabTitle", "workspaceCode", "workspaceName"] as const) {
      const value = routePageContext[key];
      if (typeof value === "string" && value.trim()) {
        snapshot[key] = compact(
          value,
          key === "path" ? 160 : key === "workspaceCode" ? 128 : 80,
        );
      }
    }
    if (routePageContext.target) {
      snapshot.target = {
        key: routePageContext.target.key,
        value: compact(routePageContext.target.value, 128) ?? "",
      };
    }
  }
  if (originPackId && originSurfaceId) {
    const packId = compact(originPackId, 128);
    const surfaceId = compact(originSurfaceId, 128);
    if (packId) snapshot.packId = packId;
    if (surfaceId) snapshot.surfaceId = surfaceId;
  }
  if (capabilityContext) {
    const summary = compact(capabilityContext.summary, 400);
    if (summary) snapshot.summary = summary;
    if (capabilityContext.data !== undefined && capabilityContext.data !== null) {
      snapshot.data = capabilityContext.data;
    }
  }
  // Unicode and JSON escaping count toward the wire budget. Drop optional labels first;
  // keep object identifiers intact so they cannot point at a different object.
  const budget = hasCapabilityContext ? 4096 : 2048;
  for (const key of ["tabTitle", "workspaceName", "title", "workspaceCode", "target", "summary"] as const) {
    if (encoder.encode(JSON.stringify(snapshot)).byteLength <= budget) break;
    snapshot[key] = null;
  }
  if (encoder.encode(JSON.stringify(snapshot)).byteLength > budget) {
    snapshot.data = undefined;
  }
  return snapshot;
}
