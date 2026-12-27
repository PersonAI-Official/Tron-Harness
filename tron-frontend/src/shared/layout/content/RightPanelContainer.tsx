import { Plus, Puzzle } from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLocation } from "react-router";

import { SlotOutlet, useCapabilityCatalog, type RouteInfo } from "@/domain/capability-ui";
import { buildCapabilityRouteInfo, localizeCapabilityText } from "@/domain/capability-pages/paths";

import {
  EditableTabs,
  TabVisibilityProvider,
  useTabVisibility,
  type EditableTab,
  type EditableTabEditInfo,
} from "@/components/editable-tabs";
import { OperateType } from "@/components/editable-tabs/types";
import { PageView } from "@/components/page-view";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { DEFAULT_TAB_ID, panelTabId, useTabStore, type CachedTabInfo } from "@/store/tabStore";
import { FILE_TAB_KEY_PREFIX, useFileTabsStore } from "@/store/fileTabsStore";
import { isDesktopHost } from "@/shared/desktop/DesktopBridge";

import { useFilePanelTarget } from "./FilePanelHostProvider";
import { useTabPanelRegistry } from "./TabPanelRegistry";
import { WorkspaceTabScope } from "./WorkspaceTabScope";

interface RightPanelTabsProps {
  tab: CachedTabInfo;
}

const CAPABILITY_TAB_KEY_PREFIX = "capability:";

interface CapabilityRightPanelTab {
  packId: string;
  surfaceId: string;
}

interface CapabilityPanelCandidate {
  key: string;
  packId: string;
  surfaceId: string;
  title: string;
  order: number;
}

function capabilityRightPanelTabKey(packId: string, surfaceId: string) {
  return `${CAPABILITY_TAB_KEY_PREFIX}${packId}:${surfaceId}`;
}

/**
 * Subscribe to the active tab's right-panel open state. Capability tabs read
 * this inside `RightPanelCapabilitySlot` (not through the `EditableTab[]`
 * memo) so toggling the panel re-renders only the plugin slot, never rebuilds
 * the tab list.
 */
function useRightPanelOpen(): boolean {
  return useTabStore((state) => {
    const activeTab = state.tabs.find((item) => item.id === state.activeTabId);
    return activeTab?.rightPanelOpen === true;
  });
}

/** The active `right-panel.tab` scope of the current route. */
function rightPanelScope(pathname: string): string {
  if (pathname === "/chats" || pathname.startsWith("/chats/")) return "chat";
  if (pathname.startsWith("/topics/")) return "topic";
  if (pathname === "/tasks" || pathname.startsWith("/tasks/")) return "task";
  return "global";
}

function surfaceMatchesScopes(surfaceScopes: string[] | undefined, activeScope: string) {
  if (!surfaceScopes || surfaceScopes.length === 0) return true;
  return surfaceScopes.includes(activeScope);
}

interface EmptyPanelContentProps {
  onAddFile?: () => void;
  onAddWeb?: () => void;
  capabilityChoices?: readonly CapabilityPanelCandidate[];
  onOpenCapability?: (candidate: CapabilityPanelCandidate) => void;
}

function EmptyPanelContent({ onAddFile, onAddWeb, capabilityChoices, onOpenCapability }: EmptyPanelContentProps) {
  const { t } = useTranslation(["common", "capability"]);
  const hasCapabilityChoices = Boolean(capabilityChoices?.length && onOpenCapability);

  if (!onAddFile && !onAddWeb && !hasCapabilityChoices) {
    return (
      <div
        className="flex h-full min-h-32 flex-col items-center justify-center gap-3 px-6 text-sm text-[var(--color-on-surface-variant)]"
        data-testid="tron-right-sidebar-empty"
      >
        {t("content.noData")}
      </div>
    );
  }

  return (
    <div
      className="flex h-full min-h-32 flex-col items-center justify-center gap-3 px-6 text-sm text-[var(--color-on-surface-variant)]"
      data-testid="tron-right-sidebar-empty"
    >
      <div className="flex w-full flex-col gap-2">
        {onAddFile ? (
          <Button
            aria-label={t("content.newFileTab")}
            onClick={onAddFile}
            type="button"
            size="lg"
            variant="outline"
            className="w-full flex items-center justify-start"
          >

            {t("files.panelTitle")}
          </Button>
        ) : null}
        {onAddWeb ? (
          <Button
            aria-label={t("content.newTab")}
            onClick={onAddWeb}
            type="button"
            size="lg"
            variant="outline"
            className="w-full flex items-center justify-start"
          >

            {t("content.browser")}
          </Button>
        ) : null}
        {hasCapabilityChoices ? (
          <div className="mt-2 flex w-full flex-col gap-1 border-t border-[var(--color-outline-variant)] pt-3" data-capability-right-panel-choices>
            <p className="px-1 pb-1 text-xs font-medium text-[var(--color-on-surface-variant)]">
              {t("capability:settings.extensionsGroup")}
            </p>
            {capabilityChoices?.map((choice) => (
              <Button
                key={choice.key}
                aria-label={choice.title}
                onClick={() => onOpenCapability?.(choice)}
                type="button"
                size="lg"
                variant="outline"
                className="w-full flex items-center justify-start gap-2"
              >
                <Puzzle size={15} aria-hidden="true" />
                <span className="min-w-0 truncate">{choice.title}</span>
              </Button>
            ))}
          </div>
        ) : null}
      </div>
    </div>
  );
}

const RightPanelTabs = memo(function RightPanelTabs({
  tab,
}: RightPanelTabsProps) {
  const { t, i18n } = useTranslation("common");
  const location = useLocation();
  const { packs } = useCapabilityCatalog();
  const [capabilityTabs, setCapabilityTabs] = useState<CapabilityRightPanelTab[]>([]);
  // Scope/route must follow THIS panel's own tab path, not the active location:
  // background tabs are kept mounted and would otherwise mis-evaluate scope
  // against another tab's route (and unmount their capability tab contents).
  // The currently visible panel can use the live location (which may change a
  // render before `cachedTabsList` is updated); background panels use their
  // stored `tab.path`.
  const panelVisible = useTabVisibility();
  const tabLocation = useMemo(() => {
    const url = new URL(tab.path, "https://tron.local");
    return { pathname: url.pathname, search: url.search };
  }, [tab.path]);
  const effectivePathname = panelVisible ? location.pathname : tabLocation.pathname;
  const effectiveSearch = panelVisible ? location.search : tabLocation.search;
  const activeRightPanelScope = rightPanelScope(effectivePathname);
  const capabilityRouteInfo = useMemo(
    () => buildCapabilityRouteInfo(effectivePathname, effectiveSearch),
    [effectivePathname, effectiveSearch],
  );
  const capabilityCandidates = useMemo<CapabilityPanelCandidate[]>(() => {
    return packs
      .flatMap((pack) => pack.surfaces
        .filter((surface) => surface.slot === "right-panel.tab"
          && surfaceMatchesScopes(surface.scopes, activeRightPanelScope))
        .map((surface) => ({
          key: capabilityRightPanelTabKey(pack.packId, surface.id),
          packId: pack.packId,
          surfaceId: surface.id,
          title: localizeCapabilityText(surface.title, i18n.language) || surface.id,
          order: surface.order ?? 100,
        })))
      .sort((left, right) => left.order - right.order);
  }, [packs, activeRightPanelScope, i18n.language]);
  // Every right-panel surface currently declared by the active catalogue,
  // independent of the current route scope. Used to drop tabs of packs that
  // were disabled/uninstalled so re-enabling a pack cannot resurrect ghosts.
  const declaredCapabilityTabKeys = useMemo(
    () => new Set(
      packs.flatMap((pack) => pack.surfaces
        .filter((surface) => surface.slot === "right-panel.tab")
        .map((surface) => capabilityRightPanelTabKey(pack.packId, surface.id))),
    ),
    [packs],
  );

  useEffect(() => {
    setCapabilityTabs((current) => {
      const next = current.filter((tab) => declaredCapabilityTabKeys.has(
        capabilityRightPanelTabKey(tab.packId, tab.surfaceId),
      ));
      return next.length === current.length ? current : next;
    });
  }, [declaredCapabilityTabKeys]);
  const {
    get,
    detachRightPanelTab, detachedRightPanelIds, returnRightPanelTab, focusRightPanelWindow,
    getRightPanelActiveKey,
    getRightPanelOwnerKey,
    getRightPanelTabs,
    openRightPanelTab,
    removeRightPanelTab,
    setRightPanelActiveKey,
    updateRightPanelTab,
  } = useTabPanelRegistry();
  const updateRightPanelState = useTabStore(
    (state) => state.updateRightPanelState,
  );

  const panelId = panelTabId(tab.tabId, tab.workspaceCode);
  const panelConfig = get(panelId);
  const dynamicTabs = getRightPanelTabs(panelId);
  const ownerKey = getRightPanelOwnerKey(panelId);
  const pageAttributesKey = `page-attributes:${panelId}`;
  const isDesktop = isDesktopHost();
  const pageAttributesTab = useMemo<EditableTab | null>(() => {
    return panelConfig?.rightPanel
      ? {
          key: pageAttributesKey,
          label: panelConfig.rightPanelLabel ?? t('content.attributes'),
          closable: false,
          children: panelConfig?.rightPanel,
        }
      : null;
  }, [pageAttributesKey, panelConfig?.rightPanel, panelConfig?.rightPanelLabel, panelId]);
  const configuredTabs = panelConfig?.rightPanelTabs ?? [];

  const fileTabKeys = useFileTabsStore((state) => state.fileTabKeys);
  const fileTabLabels = useFileTabsStore((state) => state.fileTabLabels);
  const fileTabOwners = useFileTabsStore((state) => state.fileTabOwners);
  const activeFileTabKey = useFileTabsStore((state) => state.activeKeysByOwner[panelId] ?? null);
  const openFileTab = useFileTabsStore((state) => state.openFileTab);
  const closeFileTab = useFileTabsStore((state) => state.closeFileTab);
  const setActiveFileTab = useFileTabsStore((state) => state.setActiveFileTab);

  const filesTabs = useMemo<EditableTab[]>(() => {
    if (!isDesktop) return [];

    return fileTabKeys.filter((key) => fileTabOwners[key] === panelId).map((key) => ({
      key,
      label: fileTabLabels[key] || t("files.panelTitle"),
      labelClassName: "max-w-[100px]",
      closable: true,
      // 实际内容由全局 FilePanelHost 渲染，这里仅作为 tab 标签占位。
      children: <div className="h-full w-full" />,
    }));
  }, [fileTabKeys, fileTabLabels, fileTabOwners, panelId, isDesktop, t]);

  const createWebTab = useCallback((): EditableTab => {
    const id = crypto.randomUUID();
    const stableId = `right-panel-page-${panelId}-${ownerKey ?? "default"}-${id}`;
    const newTab: EditableTab = {
      key: stableId,
      stableId,
      url: "",
      label: t("content.newTab"),
      ownerKey,
      closable: true,
      children: null,
    };
    setActiveFileTab(null, panelId);
    openRightPanelTab(panelId, newTab);
    return newTab;
  }, [openRightPanelTab, ownerKey, setActiveFileTab, t, panelId]);

  const handleOpenFileTab = useCallback(() => {
    openFileTab(panelId, panelConfig?.rightPanelDefaultFileRoot ?? null);
    updateRightPanelState(tab.tabId, { open: true });
  }, [openFileTab, panelConfig?.rightPanelDefaultFileRoot, panelId, tab.tabId, updateRightPanelState]);

  const dynamicItems = useMemo(
    () => dynamicTabs.map((item) => {
      if (item.url === undefined || !item.stableId) return item;

      return {
        ...item,
        hidden: item.ownerKey !== ownerKey,
        detachable: !detachedRightPanelIds.includes(item.stableId),
        children: detachedRightPanelIds.includes(item.stableId) ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-sm">
            <p className="text-muted-foreground">{t("content.tabDetached")}</p>
            <div className="flex flex-wrap justify-center gap-2">
              <Button variant="outline" onClick={() => focusRightPanelWindow(item.stableId!)}>{t("content.focusWindow")}</Button>
              <Button onClick={() => returnRightPanelTab(item.stableId!)}>{t("content.returnTab")}</Button>
            </div>
          </div>
        ) : (
          <PageView
            inspectionMode={Boolean(panelConfig?.onPageInspectionConfirm)}
            onInspectionConfirm={panelConfig?.onPageInspectionConfirm}
            pageId={item.stableId}
            url={item.url}
            onUrlChange={(url) => {
              updateRightPanelTab(panelId, item.stableId!, {
                key: `${item.stableId}:${url}`,
                label: url,
                url,
              });
            }}
          />
        ),
      };
    }),
    [dynamicTabs, ownerKey, panelConfig?.onPageInspectionConfirm, panelId, updateRightPanelTab, detachedRightPanelIds, focusRightPanelWindow, returnRightPanelTab, t],
  );

  const capabilityTabItems = useMemo<EditableTab[]>(() => {
    const candidates = new Map(capabilityCandidates.map((candidate) => [candidate.key, candidate]));
    return capabilityTabs.flatMap((tab) => {
      const key = capabilityRightPanelTabKey(tab.packId, tab.surfaceId);
      const candidate = candidates.get(key);
      if (!candidate) return [];
      return [{
        key,
        label: candidate.title,
        closable: true,
        children: (
          <RightPanelCapabilitySlot
            packId={tab.packId}
            surfaceId={tab.surfaceId}
            scope={activeRightPanelScope}
            route={capabilityRouteInfo}
          />
        ),
      }];
    });
  }, [activeRightPanelScope, capabilityCandidates, capabilityRouteInfo, capabilityTabs]);

  const items = useMemo(
    () => [...configuredTabs, pageAttributesTab, ...dynamicItems, ...filesTabs, ...capabilityTabItems].filter(
      (item): item is EditableTab => item !== null,
    ),
    [capabilityTabItems, configuredTabs, filesTabs, dynamicItems, pageAttributesTab],
  );

  const defaultActiveKey =
    configuredTabs[0]?.key ?? pageAttributesTab?.key ?? dynamicItems[0]?.key ?? filesTabs[0]?.key ?? capabilityTabItems[0]?.key ?? "";

  const openCapabilityTab = useCallback((candidate: CapabilityPanelCandidate) => {
    setCapabilityTabs((current) => current.some((item) => item.packId === candidate.packId && item.surfaceId === candidate.surfaceId)
      ? current
      : [...current, { packId: candidate.packId, surfaceId: candidate.surfaceId }]);
    setActiveFileTab(null, panelId);
    setRightPanelActiveKey(panelId, candidate.key);
    updateRightPanelState(tab.tabId, { open: true });
  }, [panelId, setActiveFileTab, setRightPanelActiveKey, tab.tabId, updateRightPanelState]);
  const routeActiveKey = getRightPanelActiveKey(panelId);
  const requestedActiveKey = activeFileTabKey ?? routeActiveKey ?? defaultActiveKey;
  const activeKey = items.some((item) => item.key === requestedActiveKey && !item.hidden)
    ? requestedActiveKey
    : defaultActiveKey;

  useEffect(() => {
    if (!activeFileTabKey && activeKey.startsWith(FILE_TAB_KEY_PREFIX)) {
      setActiveFileTab(activeKey, panelId);
      return;
    }
    if (!activeFileTabKey && routeActiveKey && routeActiveKey !== activeKey) {
      setRightPanelActiveKey(panelId, activeKey);
    }
  }, [activeFileTabKey, activeKey, routeActiveKey, setActiveFileTab, setRightPanelActiveKey, panelId]);

  const handleEdit = useCallback(
    (action: OperateType, info: EditableTabEditInfo) => {
      if (action !== OperateType.Remove || !info.key) return;

      if (info.key.startsWith(FILE_TAB_KEY_PREFIX)) {
        closeFileTab(info.key);
        if (info.remainingTabs?.length === 0) {
          updateRightPanelState(tab.tabId, { open: false });
        }
        return;
      }

      if (info.key.startsWith(CAPABILITY_TAB_KEY_PREFIX)) {
        setCapabilityTabs((current) => current.filter((item) => capabilityRightPanelTabKey(item.packId, item.surfaceId) !== info.key));
      } else {
        removeRightPanelTab(panelId, info.key);
        panelConfig?.onRightPanelTabClose?.(info.key);
      }
      if (info.remainingTabs?.length === 0) {
        updateRightPanelState(tab.tabId, { open: false });
      }
      if (activeKey === info.key) {
        const fallbackKey = info.remainingTabs?.find(
          (item) => item.key !== info.key,
        )?.key;
        const nextKey = fallbackKey ?? defaultActiveKey;
        if (nextKey.startsWith(FILE_TAB_KEY_PREFIX)) {
          setActiveFileTab(nextKey, panelId);
        } else {
          setRightPanelActiveKey(panelId, nextKey);
        }
      }
    },
    [activeKey, closeFileTab, defaultActiveKey, removeRightPanelTab, setActiveFileTab, setRightPanelActiveKey, panelConfig?.onRightPanelTabClose, panelId, tab.tabId, updateRightPanelState],
  );

  if (!items.length) {
    return (
      <EmptyPanelContent
        onAddFile={isDesktop ? handleOpenFileTab : undefined}
        onAddWeb={createWebTab}
        capabilityChoices={capabilityCandidates}
        onOpenCapability={openCapabilityTab}
      />
    );
  }

  return (
    <EditableTabs
      className="h-full min-h-0"
      activeKey={activeKey}
      createTab={createWebTab}
      items={items}
      keepMounted
      preserveInternalTabs={false}
      provideTabVisibility
      onEdit={handleEdit}
      onDetach={(item, position) => detachRightPanelTab(panelId, item, position)}
      onChange={(key) => {
        if (!key) return;
        if (key.startsWith(FILE_TAB_KEY_PREFIX)) {
          setActiveFileTab(key, panelId);
        } else {
          setActiveFileTab(null, panelId);
          setRightPanelActiveKey(panelId, key);
        }
      }}
      renderAddTrigger={() => (
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <Button
                aria-label={t("content.addTab")}
                size="icon-sm"
                type="button"
                variant="ghost"
              >
                <Plus aria-hidden="true" />
              </Button>
            }
          />
          <DropdownMenuContent align="end" side="bottom" sideOffset={4} className="w-44">
            {isDesktop && !panelConfig?.rightPanelBrowserOnly ? (
              <DropdownMenuItem onClick={handleOpenFileTab}>

                <span>{t("content.newFileTab")}</span>
              </DropdownMenuItem>
            ) : null}
            <DropdownMenuItem onClick={createWebTab}>

              <span>{t("content.newWebTab")}</span>
            </DropdownMenuItem>
            {capabilityCandidates.length > 0 ? (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup>
                  <DropdownMenuLabel>{t("capability:settings.extensionsGroup")}</DropdownMenuLabel>
                  {capabilityCandidates.map((candidate) => (
                    <DropdownMenuItem key={candidate.key} onClick={() => openCapabilityTab(candidate)}>
                      <Puzzle size={14} aria-hidden="true" />
                      <span className="min-w-0 truncate">{candidate.title}</span>
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuGroup>
              </>
            ) : null}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    />
  );
});

/**
 * Right-panel capability content: reads tab visibility from the surrounding
 * EditableTabs provider so keep-alive plugin surfaces receive `active`.
 */
function RightPanelCapabilitySlot({
  packId,
  surfaceId,
  scope,
  route,
}: {
  packId: string;
  surfaceId: string;
  scope: string;
  route: RouteInfo;
}) {
  const tabVisible = useTabVisibility();
  const rightPanelOpen = useRightPanelOpen();
  return (
    <SlotOutlet
      name="right-panel.tab"
      packId={packId}
      surfaceId={surfaceId}
      scope={scope}
      route={route}
      active={rightPanelOpen && tabVisible}
    />
  );
}

const RightPanelContainer = memo(function RightPanelContainer() {
  const activeTabId = useTabStore((state) => state.activeTabId ?? DEFAULT_TAB_ID);
  const cachedTabs = useTabStore((state) => state.cachedTabsList);
  const workspaceCode = useTabStore((state) => state.workspaceCode);
  const workspaceTabs = useTabStore((state) => state.workspaceTabs);
  const previousActiveTabId = useRef(activeTabId);
  const mountFilePanel = useFilePanelTarget();
  const [hostElement, setHostElement] = useState<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!hostElement) return;
    mountFilePanel(hostElement);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      mountFilePanel(hostElement);
    });
    observer.observe(hostElement);
    return () => {
      observer.disconnect();
    };
  }, [hostElement, mountFilePanel]);
  const [settledActiveTabId, setSettledActiveTabId] = useState(activeTabId);
  const switchingToDefault =
    activeTabId === DEFAULT_TAB_ID &&
    previousActiveTabId.current !== DEFAULT_TAB_ID &&
    settledActiveTabId !== DEFAULT_TAB_ID;

  useEffect(() => {
    const wasOrdinaryTab = previousActiveTabId.current !== DEFAULT_TAB_ID;
    previousActiveTabId.current = activeTabId;

    if (activeTabId !== DEFAULT_TAB_ID || !wasOrdinaryTab) {
      setSettledActiveTabId(activeTabId);
      return;
    }

    const timer = window.setTimeout(
      () => setSettledActiveTabId(DEFAULT_TAB_ID),
      0,
    );
    return () => window.clearTimeout(timer);
  }, [activeTabId]);

  const panelTabs = useMemo(() => {
    const spaces = new Set([workspaceCode, ...Object.keys(workspaceTabs)]);
    const defaultPanels: CachedTabInfo[] = Array.from(spaces).filter((code) => code !== null).map((code) => ({
      tabId: DEFAULT_TAB_ID,
      path: "/default",
      pageId: "",
      lastAccessTime: 0,
      revision: 0,
      workspaceCode: code ?? undefined,
    }));
    return [...cachedTabs, ...defaultPanels];
  }, [cachedTabs, workspaceCode, workspaceTabs]);

  if (!panelTabs.length) {
    return <EmptyPanelContent />;
  }

  if (switchingToDefault) {
    return <div className="h-full w-full" data-testid="tron-right-sidebar-transition" />;
  }

  return (
    <div ref={setHostElement} className="relative h-full w-full overflow-hidden">
      {panelTabs.map((tab) => {
        const isActive = tab.tabId === activeTabId && tab.workspaceCode === workspaceCode;
        return (
          <div
            key={panelTabId(tab.tabId, tab.workspaceCode)}
            aria-hidden={!isActive}
            className={
              isActive
                ? "relative z-10 h-full w-full"
                : "absolute inset-0 z-0 h-full w-full invisible pointer-events-none"
            }
          >
            <TabVisibilityProvider visible={isActive}>
              <WorkspaceTabScope workspaceCode={tab.workspaceCode}>
                <RightPanelTabs tab={tab} />
              </WorkspaceTabScope>
            </TabVisibilityProvider>
          </div>
        );
      })}
    </div>
  );
});

export default RightPanelContainer;
