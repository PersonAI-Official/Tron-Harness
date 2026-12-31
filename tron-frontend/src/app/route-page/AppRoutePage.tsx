import { PlatformWorkspaceScope } from "@/domain/settings/components/PlatformWorkspaceScope";
import { TabVisibilityProvider } from "@/components/editable-tabs";
import { ProfileMenuLink } from "@/domain/profile/pages/LocalProfilesPage";
import { UpdateNotification } from "@/domain/update/UpdateNotification";
import { ReleaseNotesDialog } from "@/domain/update/ReleaseNotesDialog";
import { SessionImportOnboardingPrompt } from "@/domain/session-import/components/SessionImportOnboardingPrompt";
import { ModelSetupGuardProvider } from "@/domain/model/components/ModelSetupGuardProvider";
import { useModelReadiness } from "@/domain/model/hooks/useModelReadiness";
import {
  buildSettingsNavigationWithCapabilities,
  localizeCapabilitySurfaceTitle,
  settingsNavigation,
} from "@/domain/settings/constants/settingsNavigation";
import {
  SurfacePermissionConsentDialog,
  registerCapabilityNavigator,
  useCapabilityCatalog,
  useCapabilitySettingsPages,
  useCapabilityUiLoader,
  useCapabilityUiReady,
} from "@/domain/capability-ui";
import { SettingsShell } from "@/shared/layout/SettingsShell";
import { TronShell } from "@/shared/layout/Shell";
import { useChatSessionLifecycle } from "@/shared/layout/chat/hooks/useChatSessionLifecycle";
import { useSessionActivityEvents } from "@/shared/layout/chat/hooks/useSessionActivity";
import { TabPanelRegistryProvider } from "@/shared/layout/content/TabPanelRegistry";
import { useToast } from "@/components/ui/toast";
import { DEFAULT_TAB_ID, useTabStore, type CachedTabInfo } from "@/store/tabStore";
import { useAppShellStore } from "@/store/appShellStore";
import { WorkspaceTabScope } from "@/shared/layout/content/WorkspaceTabScope";
import { MotionReveal } from "@/shared/motion";
import {
  useMemo,
  useEffect,
  useRef,
  ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import {
  matchPath,
  Navigate,
  Route,
  Routes,
  UNSAFE_LocationContext,
  useLocation,
  useNavigate,
  useNavigationType,
} from "react-router";
import ConsoleFallbackPage from "./ConsoleFallbackPage";
import SuspendedRoute from "./SuspendedRoute";
import { appRoutes } from "@/router/routes";
import { routePages } from "@/router/pageRegistry";
import { consoleNavigationItems, resolveActiveItem } from "./ConsoleFallbackRoutePage";

function usesInPlaceSearch(pageId?: string) {
  return (
    pageId === "resources.detail" ||
    pageId === "settings.resourcesDetail"
  );
}

const CAPABILITY_PAGE_ROUTE_PATH = "/capability-pages/:packId/:surfaceId";
const MAX_KEEP_ALIVE_CAPABILITY_TABS = 4;

function pathnameOnly(path: string): string {
  const questionMarkIndex = path.indexOf("?");
  return questionMarkIndex === -1 ? path : path.slice(0, questionMarkIndex);
}

function activeTabOwnsLocation(activeTabPath: string | undefined, pathname: string) {
  if (!activeTabPath) return false;
  return new URL(activeTabPath, "https://tron.local").pathname === pathname;
}

function routeRenderKeyForLocation(
  pathname: string,
  search: string,
  pageId?: string,
) {
  if (pageId === "settings.variablesDetail") {
    // Changing edit mode must not replace the form while the user is typing.
    // A different variable still gets a fresh component and draft.
    const parameters = new URLSearchParams(search);
    parameters.delete("mode");
    return `${pathname}?${parameters.toString()}`;
  }
  if (pageId === "settings.capabilityPackDetail") {
    // The detail page owns its `tab` query; switching tabs must keep the
    // mounted page and its loaded pack instead of remounting and re-fetching.
    const parameters = new URLSearchParams(search);
    parameters.delete("tab");
    const remaining = parameters.toString();
    return remaining ? `${pathname}?${remaining}` : pathname;
  }
  return usesInPlaceSearch(pageId) ? pathname : `${pathname}${search}`;
}

function resolveAppRoute(pathname: string, search: string) {
  const exactRoute = `${pathname}${search}`;
  const route =
    appRoutes.find((item) => item.route === exactRoute) ??
    appRoutes.find((item) => item.route === pathname) ??
    appRoutes.find((item) => {
      const routePathname = new URL(item.route, "https://tron.local").pathname;
      return (
        routePathname.includes(":") &&
        Boolean(matchPath({ end: true, path: routePathname }, pathname))
      );
    });

  const Component = route ? routePages[route.pageId] : undefined;

  return route && Component ? { Component, route } : undefined;
}

function resolveActiveItemByLabel(label: string) {
  return consoleNavigationItems.find((item) => item.label === label);
}

function CachedRouteLocationProvider({
  children,
  path,
}: {
  children: ReactNode;
  path: string;
}) {
  const navigationType = useNavigationType();
  const location = useMemo(() => {
    const url = new URL(path, "https://tron.local");

    return {
      hash: url.hash,
      key: `cached:${path}`,
      pathname: url.pathname,
      search: url.search,
      state: null,
    };
  }, [path]);

  return (
    <UNSAFE_LocationContext.Provider value={{ location, navigationType }}>
      {children}
    </UNSAFE_LocationContext.Provider>
  );
}

export default function AppRoutePage() {
  // Mount the capability UI kernel once for the authenticated shell.
  useCapabilityUiLoader();
  return (
    <>
      <WorkspaceRoutes />
      <UpdateNotification />
      <ReleaseNotesDialog />
      <SurfacePermissionConsentDialog />
    </>
  );
}

function WorkspaceRoutes() {
  const readiness = useModelReadiness();
  useEffect(() => {
    void useAppShellStore.getState().loadShortcutDefaults().catch((error: unknown) => {
      console.warn("Unable to load shortcut defaults; using bundled defaults", error);
    });
  }, []);

  useChatSessionLifecycle();
  useSessionActivityEvents();
  const { pathname, search, key: locationKey } = useLocation();
  const navigate = useNavigate();
  const capabilityCatalog = useCapabilityCatalog();
  const capabilitySettingsPages = useCapabilitySettingsPages();
  const capabilityUiReady = useCapabilityUiReady();
  const toast = useToast();

  useEffect(() => registerCapabilityNavigator((to) => navigate(to)), [navigate]);

  useEffect(() => {
    // @personai/agent-ui-chat-react renders a plain <a href> inside diagnostic
    // notices. Keep same-origin trace navigation inside the current workspace.
    const handleDiagnosticNavigation = (event: MouseEvent) => {
      if (
        event.defaultPrevented ||
        event.button !== 0 ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        event.altKey
      ) {
        return;
      }
      const target = event.target;
      if (!(target instanceof Element)) return;
      const anchor = target.closest(".ef-chat__run-notice-diagnostic a[href]");
      if (!(anchor instanceof HTMLAnchorElement)) return;
      if (anchor.target && anchor.target !== "_self") return;
      if (anchor.hasAttribute("download")) return;
      const rawHref = anchor.getAttribute("href")?.trim();
      if (!rawHref) return;
      if (rawHref.startsWith("/") && !rawHref.startsWith("//")) {
        event.preventDefault();
        navigate(rawHref);
        return;
      }
      const url = new URL(anchor.href, window.location.href);
      if (url.origin !== window.location.origin) return;
      event.preventDefault();
      navigate(`${url.pathname}${url.search}${url.hash}`);
    };
    document.addEventListener("click", handleDiagnosticNavigation);
    return () => document.removeEventListener("click", handleDiagnosticNavigation);
  }, [navigate]);
  const { t, i18n } = useTranslation();
  const language = i18n.resolvedLanguage ?? i18n.language;
  const observabilityWorkspace = pathname.startsWith("/settings/observability/") ? new URLSearchParams(search).get("workspaceCode") : null;
  const scopedSettingsNavigation = useMemo(() => {
    const base = settingsNavigation.map((group) => group.groupKey === "observability" && observabilityWorkspace
      ? { ...group, items: group.items.map((item) => ({ ...item, href: `${item.href}?${new URLSearchParams({ workspaceCode: observabilityWorkspace })}` })) }
      : group);
    return buildSettingsNavigationWithCapabilities(base, capabilitySettingsPages, language);
  }, [observabilityWorkspace, capabilitySettingsPages, language]);
  const chatSessionCode =
    pathname === "/chats"
      ? new URLSearchParams(search).get("sessionCode")?.trim() ?? ""
      : "";
  const chatDraftCode = pathname === "/chats"
    ? new URLSearchParams(search).get("draftCode")?.trim() ?? ""
    : "";
  const isBareChatsRoute = pathname === "/chats" && !chatSessionCode && !chatDraftCode;

  const addTab = useTabStore((state) => state.addTab);
  const addToCache = useTabStore((state) => state.addToCache);
  const cachedTabsList = useTabStore((state) => state.cachedTabsList);
  const activeTabId = useTabStore((state) => state.activeTabId);
  const workspaceCode = useTabStore((state) => state.workspaceCode);
  const pendingWorkspacePath = useTabStore((state) => state.pendingWorkspacePath);
  const selectedWorkspaceCode = useAppShellStore((state) => state.selectedSecondarySpaceId || state.selectedPrimarySpaceId);
  const activeTabPath = useTabStore((state) =>
    state.tabs.find((tab) => tab.id === state.activeTabId)?.path,
  );
  const useActiveLocationSearch = activeTabOwnsLocation(activeTabPath, pathname);
  const resolved = resolveAppRoute(pathname, search);
  const isSettingsRoute = resolved?.route.layout === "settings";
  const hasVisitedConsoleRef = useRef(!isSettingsRoute);
  const lastConsoleRouteRef = useRef(isSettingsRoute ? undefined : resolved);
  if (!isSettingsRoute) {
    hasVisitedConsoleRef.current = true;
    if (resolved) {
      lastConsoleRouteRef.current = resolved;
    }
  }
  const capabilityPageMatch = resolved?.route.pageId === "capability.page"
    ? matchPath({ path: "/capability-pages/:packId/:surfaceId", end: true }, pathname)
    : null;
  const capabilityPagePackId = capabilityPageMatch?.params.packId;
  const capabilityPageSurfaceId = capabilityPageMatch?.params.surfaceId;
  const capabilityPageSurface = capabilityPagePackId && capabilityPageSurfaceId
    ? capabilityCatalog.packs
        .find((pack) => pack.packId === capabilityPagePackId)
        ?.surfaces.find((surface) => surface.id === capabilityPageSurfaceId)
    : undefined;
  const capabilityTabTitle = capabilityPageSurface
    ? localizeCapabilitySurfaceTitle(capabilityPageSurface.title, language) || undefined
    : undefined;
  const capabilityActiveNav = capabilityPagePackId && capabilityPageSurfaceId
    ? `capability:${capabilityPagePackId}/${capabilityPageSurfaceId}`
    : undefined;
  const settingsCapabilityActiveItem = (() => {
    if (resolved?.route.pageId !== "settings.capabilityPage") return undefined;
    const match = matchPath({ path: "/settings/capability-pages/:packId/:surfaceId", end: true }, pathname);
    const packId = match?.params.packId;
    const surfaceId = match?.params.surfaceId;
    if (!packId || !surfaceId) return undefined;
    const page = capabilitySettingsPages.find((item) => item.packId === packId && item.surfaceId === surfaceId);
    return page ? localizeCapabilitySurfaceTitle(page.title, language) || page.packName : undefined;
  })();
  // Keep at most 4 non-active keep-alive capability pages mounted, ordered by
  // most recent access. Tabs beyond the limit keep their store entry/cache but
  // unmount; navigating to one remounts it and refreshes its lastAccessTime.
  const keepAliveMountedTabIds = useMemo(() => {
    const candidates: CachedTabInfo[] = [];
    for (const cachedTab of cachedTabsList) {
      if (cachedTab.pageId !== "capability.page") continue;
      const isCurrentTab = cachedTab.tabId === activeTabId && cachedTab.workspaceCode === workspaceCode;
      if (isCurrentTab) continue;
      const cachedCapabilityMatch = matchPath(
        { path: CAPABILITY_PAGE_ROUTE_PATH, end: true },
        pathnameOnly(cachedTab.path),
      );
      if (!cachedCapabilityMatch) continue;
      const cachedPack = capabilityCatalog.packs.find(
        (pack) => pack.packId === cachedCapabilityMatch.params.packId,
      );
      const cachedSurface = cachedPack?.surfaces.find(
        (surface) => surface.id === cachedCapabilityMatch.params.surfaceId,
      );
      if (cachedSurface?.keepAlive !== true) continue;
      candidates.push(cachedTab);
    }
    candidates.sort((left, right) => right.lastAccessTime - left.lastAccessTime);
    return new Set(candidates.slice(0, MAX_KEEP_ALIVE_CAPABILITY_TABS).map((tab) => tab.tabId));
  }, [activeTabId, cachedTabsList, capabilityCatalog.packs, workspaceCode]);

  // Disabling/uninstalling a capability pack removes it from the surface
  // catalogue. Close any tabs that still point at its pages (and any surface
  // that is no longer a routable `page`) instead of leaving dead tabs behind.
  useEffect(() => {
    if (!capabilityUiReady || capabilityCatalog.error) return;
    const state = useTabStore.getState();
    const isStaleCapabilityPath = (path: string): boolean => {
      const match = matchPath(
        { path: CAPABILITY_PAGE_ROUTE_PATH, end: true },
        pathnameOnly(path),
      );
      if (!match) return false;
      const pack = capabilityCatalog.packs.find((item) => item.packId === match.params.packId);
      const surface = pack?.surfaces.find((item) => item.id === match.params.surfaceId);
      return !surface || surface.slot !== "page";
    };
    const staleTabIds = new Set<string>();
    for (const tab of state.tabs) {
      if (isStaleCapabilityPath(tab.path)) staleTabIds.add(tab.id);
    }
    for (const workspace of Object.values(state.workspaceTabs)) {
      for (const tab of workspace.tabs) {
        if (isStaleCapabilityPath(tab.path)) staleTabIds.add(tab.id);
      }
    }
    if (staleTabIds.size === 0) return;

    const currentPageIsStale =
      resolved?.route.pageId === "capability.page"
      && !(capabilityPageSurface && capabilityPageSurface.slot === "page");
    state.removeTabs([...staleTabIds]);
    if (currentPageIsStale) {
      const updated = useTabStore.getState();
      const nextActiveTab = updated.tabs.find((tab) => tab.id === updated.activeTabId);
      navigate(
        nextActiveTab && nextActiveTab.id !== DEFAULT_TAB_ID
          ? nextActiveTab.path
          : "/workspace",
      );
    }
    toast.warning(t("capability:tab.closedPackUnavailable"));
  }, [
    capabilityCatalog.error,
    capabilityCatalog.packs,
    capabilityPageSurface,
    capabilityUiReady,
    navigate,
    resolved?.route.pageId,
    t,
    toast,
  ]);

  const routeRenderKey = routeRenderKeyForLocation(
    pathname,
    search,
    resolved?.route.pageId,
  );
  // 渲染所有缓存的 tab 内容
  const cachedRouteContents = useMemo(() => {
    return cachedTabsList.map((cachedTab) => {
      // These editors own version selection in the query string. Keep their
      // instance alive while injecting the current query into the active tab.
      const isCurrentTab = cachedTab.tabId === activeTabId && cachedTab.workspaceCode === workspaceCode;
      const useCurrentSearch =
        isCurrentTab &&
        usesInPlaceSearch(cachedTab.pageId) &&
        useActiveLocationSearch;

      // cachedTab.path 可能包含查询参数，需要拆分为 pathname 和 search
      const questionMarkIndex = cachedTab.path.indexOf("?");
      const cachedPathname =
        questionMarkIndex === -1
          ? cachedTab.path
          : cachedTab.path.slice(0, questionMarkIndex);
      const cachedSearch =
        questionMarkIndex === -1 ? "" : cachedTab.path.slice(questionMarkIndex);
      const searchParam = useCurrentSearch ? search : cachedSearch;

      const cachedResolved = resolveAppRoute(cachedPathname, searchParam);
      if (!cachedResolved) {
        return null;
      }

      const { Component, route: cachedRoute } = cachedResolved;
      if (cachedRoute.pageId === "capability.page" && !isCurrentTab) {
        const cachedCapabilityMatch = matchPath({ path: "/capability-pages/:packId/:surfaceId", end: true }, cachedPathname);
        const cachedPack = cachedCapabilityMatch
          ? capabilityCatalog.packs.find((pack) => pack.packId === cachedCapabilityMatch.params.packId)
          : undefined;
        const cachedSurface = cachedPack?.surfaces.find((surface) => surface.id === cachedCapabilityMatch?.params.surfaceId);
        if (cachedSurface?.keepAlive !== true) return null;
        if (!keepAliveMountedTabIds.has(cachedTab.tabId)) return null;
      }
      return (
        <MotionReveal
          key={`${cachedTab.tabId}:${cachedTab.revision}`}
          hidden={!isCurrentTab}
          disabled={!isCurrentTab}
          preset="fade"
          replayKey={isCurrentTab ? "active" : "cached"}
          className="h-full"
        >
          <TabVisibilityProvider visible={isCurrentTab && !isSettingsRoute}>
            <WorkspaceTabScope workspaceCode={cachedTab.workspaceCode}>
              <TabPanelRegistryProvider tabId={cachedTab.tabId}>
                <CachedRouteLocationProvider path={`${cachedPathname}${searchParam}`}>
                  <Routes>
                    <Route path={new URL(cachedRoute.route, "https://tron.local").pathname} element={<SuspendedRoute><Component /></SuspendedRoute>} />
                  </Routes>
                </CachedRouteLocationProvider>
              </TabPanelRegistryProvider>
            </WorkspaceTabScope>
          </TabVisibilityProvider>
        </MotionReveal>
      );
    });
  }, [activeTabId, cachedTabsList, search, useActiveLocationSearch, workspaceCode, capabilityCatalog.packs, keepAliveMountedTabIds, isSettingsRoute]);

  useEffect(() => {
    const currentPath = `${pathname}${search}`;
    const state = useTabStore.getState();
    const selection = useAppShellStore.getState();
    const requestedWorkspace = new URLSearchParams(search).get("workspaceCode");
    const ownerWorkspace = state.getWorkspaceForPath(currentPath);
    // The shell resolves workspace navigation first. Never insert the previous
    // URL into the new space while its router transition is still pending.
    if (!workspaceCode || state.workspaceCode !== workspaceCode
      || workspaceCode !== (selection.selectedSecondarySpaceId || selection.selectedPrimarySpaceId)
      || (state.pendingWorkspacePath && state.pendingWorkspacePath !== currentPath)
      || (requestedWorkspace && requestedWorkspace !== workspaceCode)
      || (ownerWorkspace && ownerWorkspace !== workspaceCode)) return;
    state.finishWorkspaceSwitch(currentPath);
    if (pathname === "/chats" && (chatSessionCode || chatDraftCode) && !requestedWorkspace) {
      const params = new URLSearchParams(search);
      params.set("workspaceCode", workspaceCode);
      navigate(`${pathname}?${params}`, { replace: true });
      return;
    }
    if (!isBareChatsRoute && resolved && resolved.route.layout !== "settings") {
      const requestedSessionCode =
        resolved.route.pageId === "chats.index" ? chatSessionCode : "";
      const sessionActiveNav = requestedSessionCode
        ? `chat-session:${requestedSessionCode}`
        : resolved.route.pageId === "chats.index" && chatDraftCode
          ? `chat-draft:${chatDraftCode}`
          : undefined;
      const existingSessionTab = sessionActiveNav
        ? useTabStore
            .getState()
            .tabs.find((tab) => tab.activeNav === sessionActiveNav)
        : undefined;
      const exactNavItem = resolveActiveItem(pathname);
      const navItem =
        exactNavItem ??
        resolveActiveItemByLabel(resolved.route.activeNav);
      const topicActiveNav =
        resolved.route.pageId === "topics.detail"
          ? `topic:${pathname}`
          : undefined;
      const existingTopicTab = topicActiveNav
        ? useTabStore
            .getState()
            .tabs.find((tab) => tab.activeNav === topicActiveNav)
        : undefined;
      const hasResolvedTopicTitle =
        Boolean(existingTopicTab && !existingTopicTab.titleTranslationKey && existingTopicTab.title);
      const titleTranslationKey = chatDraftCode && !requestedSessionCode
        ? "shell:chatSidebar.newChat"
        : sessionActiveNav || hasResolvedTopicTitle
        ? undefined
        : exactNavItem?.translationKey ?? resolved.route.titleTranslationKey ?? navItem?.translationKey;
      const tabTitle = chatDraftCode && !requestedSessionCode
        ? t("shell:chatSidebar.newChat")
        : sessionActiveNav
        ? existingSessionTab?.title ?? "New chat"
        : hasResolvedTopicTitle
        ? existingTopicTab!.title
        : capabilityTabTitle
          ? capabilityTabTitle
          : titleTranslationKey
            ? t(titleTranslationKey)
            : resolved.route.title;
      const activeNav = sessionActiveNav ?? topicActiveNav ?? capabilityActiveNav ?? resolved.route.activeNav;

      // Stateful detail pages react to their query themselves. Replacing their
      // cache entry on every version change races with that page-level reload.
      const shouldIgnoreSearch = usesInPlaceSearch(resolved.route.pageId);
      const lookupPath =
        shouldIgnoreSearch && !sessionActiveNav ? pathname : currentPath;

      // 调用 addTab，它会根据 activeNav 复用已存在的 tab，或创建新 tab
      const tabId = addTab({
        title: tabTitle,
        titleTranslationKey,
        path: lookupPath,
        closable: true,
        activeNav,
      });

      // 获取这个 tab 的当前状态
      const tab = useTabStore.getState().tabs.find((t) => t.id === tabId);

      if (tab) {
        // 检查 path 是否改变
        const pathChanged = tab.path !== lookupPath;

        // 如果 path 改变了，需要清除该 tab 的缓存，让组件重新渲染
        const previousUrl = new URL(tab.path, "https://tron.local");
        const nextUrl = new URL(lookupPath, "https://tron.local");
        previousUrl.searchParams.delete("workspaceCode");
        nextUrl.searchParams.delete("workspaceCode");
        if (pathChanged && previousUrl.toString() !== nextUrl.toString()) {
          useTabStore.getState().removeFromCache(tabId);
        }

        // 更新 tab 的 path 和 title（如果它们与当前路径不一致）
        if (tab.path !== lookupPath) {
          useTabStore.getState().updateTab(tabId, { path: lookupPath });
        }
        if (
          tab.title !== tabTitle ||
          tab.titleTranslationKey !== titleTranslationKey
        ) {
          useTabStore
            .getState()
            .updateTab(tabId, { title: tabTitle, titleTranslationKey });
        }

        // 设置为当前活动的 tab
        useTabStore.getState().setActiveTab(tabId);

        // 更新缓存
        addToCache(tabId, lookupPath, resolved.route.pageId);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    pathname,
    search,
    // 关闭最后一个标签页会保留 URL；同地址再次导航也需要重建页面缓存。
    locationKey,
    resolved?.route.pageId,
    capabilityTabTitle,
    capabilityActiveNav,
    workspaceCode,
    selectedWorkspaceCode,
    pendingWorkspacePath,
    navigate,
  ]);

  if (isBareChatsRoute) {
    return <Navigate replace to="/workspace" />;
  }

  if (/^\/observability(?:\/|$)/.test(pathname)) {
    return <Navigate replace to={`${pathname === "/observability" ? "/settings/observability/dashboard" : `/settings${pathname}`}${search}`} />;
  }

  const shellRoute = isSettingsRoute ? lastConsoleRouteRef.current?.route : resolved?.route;
  const shouldRenderConsoleShell = hasVisitedConsoleRef.current;

  return (
    <ModelSetupGuardProvider>
      {shouldRenderConsoleShell ? (
        <TronShell
          active={!isSettingsRoute}
          activeItem={
            shellRoute?.activeNav ?? (!isSettingsRoute ? resolveActiveItem(pathname)?.label : undefined) ?? "Apps"
          }
          contentClassName={shellRoute?.shellConfig?.contentClassName}
          searchPlaceholder={
            shellRoute?.shellConfig?.searchPlaceholder
              ? t("shell:placeholders.search")
              : undefined
          }
          userMenuContent={<ProfileMenuLink />}
        >
          {cachedRouteContents}
          {!isSettingsRoute && !resolved && pathname !== "/workspace" ? <ConsoleFallbackPage /> : null}
          <SessionImportOnboardingPrompt enabled={!isSettingsRoute && pathname === "/workspace" && Boolean(readiness.data?.chatReady)} />
        </TronShell>
      ) : null}
      {isSettingsRoute && resolved ? (
        <SettingsShell
          activeItem={resolved.route.pageId === "settings.capabilityPage"
            ? settingsCapabilityActiveItem ?? t("capability:settings.extensionsGroup")
            : resolved.route.settingsNav ?? resolved.route.title}
          contentClassName={resolved.route.shellConfig?.contentClassName}
          items={scopedSettingsNavigation}
        >
          <MotionReveal preset="fade" replayKey={pathname} className="h-full">
          <Routes>
            <Route path={new URL(resolved.route.route, "https://tron.local").pathname} element={<SuspendedRoute>{ /^observability\./.test(resolved.route.pageId)
              ? <PlatformWorkspaceScope inlineFilter={["observability.dashboard", "observability.logs", "observability.metrics", "observability.traces", "observability.traceDetail"].includes(resolved.route.pageId)} showScopeHelp={!["observability.dashboard", "observability.logs", "observability.traces", "observability.metrics"].includes(resolved.route.pageId)} allowAll={resolved.route.pageId.startsWith("observability.")}><resolved.Component key={routeRenderKey} /></PlatformWorkspaceScope>
              : <resolved.Component key={routeRenderKey} /> }</SuspendedRoute>} />
          </Routes>
          </MotionReveal>
        </SettingsShell>
      ) : null}
    </ModelSetupGuardProvider>
  );
}
