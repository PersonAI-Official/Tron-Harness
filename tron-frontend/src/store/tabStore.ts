
import { create } from "zustand";
import { clearChatWorkspaces, rememberChatWorkspace } from "@/shared/api/chatWorkspaceScope";

export interface TabItem {
  id: string;
  title: string;
  titleTranslationKey?: string;
  initialChatMessage?: string;
  path: string;
  closable: boolean;
  activeNav?: string;
  rightPanelOpen?: boolean;
  rightPanelSize?: number;
  hide?: boolean;
}

export interface TabRightPanelState {
  open?: boolean;
  size?: number;
}

// 缓存的 tab 信息
export interface CachedTabInfo {
  tabId: string;
  path: string;
  pageId: string;
  lastAccessTime: number;
  revision: number;
  workspaceCode?: string;
}

interface WorkspaceTabs {
  tabs: TabItem[];
  activeTabId: string | null;
}

export const DEFAULT_TAB_ID = "default_tab";

export function panelTabId(tabId: string | null, workspaceCode: string | null | undefined) {
  return (!tabId || tabId === DEFAULT_TAB_ID) && workspaceCode
    ? `${DEFAULT_TAB_ID}:${workspaceCode}`
    : tabId ?? DEFAULT_TAB_ID;
}

function createDefaultTab(): TabItem {
  return {
    id: DEFAULT_TAB_ID,
    title: "",
    path: "/",
    closable: false,
    rightPanelOpen: false,
    rightPanelSize: 520,
    hide: true,
  };
}

interface TabState {
  workspaceCode: string | null;
  workspaceTabs: Record<string, WorkspaceTabs>;
  pendingWorkspacePath: string | null;
  switchWorkspace: (workspaceCode: string, requestedPath?: string) => string | null;
  finishWorkspaceSwitch: (path: string) => void;
  getAllTabs: () => TabItem[];
  getPanelOwnerIds: () => string[];
  getWorkspaceForPath: (path: string) => string | undefined;
  tabs: TabItem[];
  activeTabId: string | null;
  cachedTabsMap: Map<string, CachedTabInfo>; // key: tabId, value: 缓存信息
  cachedTabsList: CachedTabInfo[]; // 缓存的 tab 列表，用于渲染
  resetVersion: number;
  maxCachedTabs: number; // 最大缓存数量
  addTab: (tab: Omit<TabItem, "id">) => string;
  closeTab: (tabId: string) => string | null;
  removeTab: (tabId: string) => void;
  removeTabs: (tabIds: readonly string[]) => void;
  refreshTab: (tabId: string) => void;
  setActiveTab: (tabId: string) => void;
  updateRightPanelState: (
    tabId: string,
    panelState: TabRightPanelState
  ) => void;
  updateTab: (tabId: string, updates: Partial<Omit<TabItem, "id">>) => void;
  clearAllTabs: () => void;
  resetAllTabs: () => void;
  getTabByPath: (path: string) => TabItem | undefined;
  getTabByActiveNav: (activeNav: string) => TabItem | undefined;
  addToCache: (tabId: string, path: string, pageId: string) => void;
  removeFromCache: (tabId: string) => void;
  isTabCached: (tabId: string) => boolean;
}

function generateTabId(): string {
  return `tab-${Date.now()}-${Math.random().toString(36).substr(2, 9)}`;
}

function chatIdentity(path: string) {
  const url = new URL(path, "https://tron.local");
  if (url.pathname !== "/chats") return null;
  return url.searchParams.get("sessionCode") || url.searchParams.get("draftCode");
}

function rememberTabWorkspace(tab: TabItem, workspaceCode: string | null) {
  const url = new URL(tab.path, "https://tron.local");
  if (url.pathname === "/chats" && workspaceCode) {
    rememberChatWorkspace(url.searchParams.get("sessionCode") ?? "", workspaceCode);
  }
}

export const useTabStore = create<TabState>()((set, get) => ({
  workspaceCode: null,
  workspaceTabs: {},
  pendingWorkspacePath: null,
  switchWorkspace: (workspaceCode, requestedPath) => {
    const state = get();
    if (state.workspaceCode === workspaceCode) return null;
    if (!state.workspaceCode) {
      state.tabs.forEach((tab) => rememberTabWorkspace(tab, workspaceCode));
      const cachedTabsList = state.cachedTabsList.map((tab) => ({ ...tab, workspaceCode }));
      set({ workspaceCode, cachedTabsList, cachedTabsMap: new Map(cachedTabsList.map((tab) => [tab.tabId, tab])) });
      return null;
    }
    const workspaceTabs = { ...state.workspaceTabs, [state.workspaceCode]: { tabs: state.tabs, activeTabId: state.activeTabId } };
    const target = workspaceTabs[workspaceCode] ?? { tabs: [createDefaultTab()], activeTabId: DEFAULT_TAB_ID };
    delete workspaceTabs[workspaceCode];
    const active = target.tabs.find((tab) => tab.id === target.activeTabId);
    const path = requestedPath ?? (active && !active.hide ? active.path : "/workspace");
    set({ ...target, workspaceCode, workspaceTabs, pendingWorkspacePath: path });
    return path;
  },
  finishWorkspaceSwitch: (path) => {
    if (get().pendingWorkspacePath === path) set({ pendingWorkspacePath: null });
  },
  getAllTabs: () => {
    const state = get();
    return [...state.tabs, ...Object.values(state.workspaceTabs).flatMap((workspace) => workspace.tabs)];
  },
  getPanelOwnerIds: () => {
    const state = get();
    return [
      ...state.tabs.map((tab) => panelTabId(tab.id, state.workspaceCode)),
      ...Object.entries(state.workspaceTabs).flatMap(([code, workspace]) => workspace.tabs.map((tab) => panelTabId(tab.id, code))),
    ];
  },
  getWorkspaceForPath: (path) => {
    const identity = chatIdentity(path);
    if (!identity) return undefined;
    const state = get();
    if (state.tabs.some((tab) => chatIdentity(tab.path) === identity)) return state.workspaceCode ?? undefined;
    return Object.entries(state.workspaceTabs).find(([, workspace]) => workspace.tabs.some((tab) => chatIdentity(tab.path) === identity))?.[0];
  },
  tabs: [createDefaultTab()],
  activeTabId: DEFAULT_TAB_ID,
  cachedTabsMap: new Map(),
  cachedTabsList: [],
  resetVersion: 0,
  maxCachedTabs: 10, // 最多缓存 10 个 tab

  addTab: (tab) => {
    const state = get();

    // 首先根据 path 精确查找
    const existingTabByPath = state.tabs.find((t) => t.path === tab.path);
    if (existingTabByPath) {
      // 找到了精确匹配的 tab，只更新 activeTabId
      if (state.activeTabId !== existingTabByPath.id) {
        set({ activeTabId: existingTabByPath.id });
      }
      return existingTabByPath.id;
    }

    // 如果有 activeNav，根据 activeNav 查找已存在的 tab
    if (tab.activeNav) {
      const existingTabByNav = state.tabs.find(
        (t) => t.activeNav === tab.activeNav
      );
      if (existingTabByNav) {
        // 找到了同 activeNav 的 tab，返回它的 ID
        // 不在这里更新 activeTabId，让外部调用者决定
        return existingTabByNav.id;
      }
    }

    // 创建新 tab
    const newTab: TabItem = {
      ...tab,
      id: generateTabId(),
      rightPanelOpen: tab.rightPanelOpen ?? false,
      rightPanelSize: tab.rightPanelSize ?? 520,
    };
    rememberTabWorkspace(newTab, state.workspaceCode);

    set({
      tabs: [...state.tabs, newTab],
      activeTabId: newTab.id,
    });

    return newTab.id;
  },

  /**
   * Closes a closable tab. Returns the path the caller should navigate to
   * when the closed tab was the active one, or null when there is nothing
   * to navigate (tab not closable, or an inactive tab was closed).
   */
  closeTab: (tabId) => {
    const state = get();
    const target = state.tabs.find((tab) => tab.id === tabId);
    if (!target?.closable) return null;

    const wasActive = state.activeTabId === tabId;
    get().removeTab(tabId);
    if (!wasActive) return null;

    const nextActiveTab = get().tabs.find(
      (tab) => tab.id === get().activeTabId
    );
    // Keep the current router location when the last visible tab closes.
    // The shell renders its empty workspace from the tab store, while navigating
    // to `/` would remount the entry route and re-run bootstrap redirects.
    return nextActiveTab?.id === DEFAULT_TAB_ID
      ? null
      : nextActiveTab?.path ?? "/workspace";
  },

  removeTab: (tabId) => get().removeTabs([tabId]),

  removeTabs: (tabIds) => {
    const tabIdSet = new Set(
      tabIds.filter((tabId) => tabId !== DEFAULT_TAB_ID)
    );
    if (tabIdSet.size === 0) return;

    set((state) => {
      const defaultTab =
        state.tabs.find((tab) => tab.id === DEFAULT_TAB_ID) ??
        createDefaultTab();
      const tabs = [
        defaultTab,
        ...state.tabs.filter(
          (tab) => tab.id !== DEFAULT_TAB_ID && !tabIdSet.has(tab.id)
        ),
      ];
      let nextActiveTabId = state.activeTabId;

      if (!nextActiveTabId || !tabs.some((tab) => tab.id === nextActiveTabId)) {
        nextActiveTabId = DEFAULT_TAB_ID;
      }

      if (state.activeTabId && tabIdSet.has(state.activeTabId)) {
        if (tabs.length > 0) {
          const removedIndex = state.tabs.findIndex(
            (tab) => tab.id === state.activeTabId
          );
          const nextIndex = Math.min(removedIndex, tabs.length - 1);
          nextActiveTabId = tabs[nextIndex]?.id || DEFAULT_TAB_ID;
        } else {
          nextActiveTabId = DEFAULT_TAB_ID;
        }
      }

      // 从缓存中移除
      const newCachedTabsMap = new Map(state.cachedTabsMap);
      tabIdSet.forEach((tabId) => newCachedTabsMap.delete(tabId));
      const newCachedTabsList = Array.from(newCachedTabsMap.values());

      return {
        tabs,
        activeTabId: nextActiveTabId,
        workspaceTabs: Object.fromEntries(Object.entries(state.workspaceTabs).map(([code, workspace]) => {
          const remainingTabs = workspace.tabs.filter((tab) => !tabIdSet.has(tab.id));
          const activeTabId = remainingTabs.some((tab) => tab.id === workspace.activeTabId)
            ? workspace.activeTabId
            : remainingTabs.find((tab) => !tab.hide)?.id ?? DEFAULT_TAB_ID;
          return [code, { tabs: remainingTabs, activeTabId }];
        })),
        cachedTabsMap: newCachedTabsMap,
        cachedTabsList: newCachedTabsList,
      };
    });
  },

  refreshTab: (tabId) => {
    set((state) => {
      const cachedTab = state.cachedTabsMap.get(tabId);
      if (!cachedTab) return state;

      const cachedTabsMap = new Map(state.cachedTabsMap);
      cachedTabsMap.set(tabId, {
        ...cachedTab,
        lastAccessTime: Date.now(),
        revision: cachedTab.revision + 1,
      });
      return {
        cachedTabsMap,
        cachedTabsList: Array.from(cachedTabsMap.values()),
      };
    });
  },

  setActiveTab: (tabId) => {
    const tab = get().tabs.find((t) => t.id === tabId);
    if (tab) {
      set({ activeTabId: tabId });
    }
  },

  updateRightPanelState: (tabId, panelState) => {
    set((state) => {
      let changed = false;
      const update = (tabs: TabItem[]) => tabs.map((tab) => {
        if (tab.id !== tabId) return tab;

        const nextOpen = panelState.open ?? tab.rightPanelOpen;
        const nextSize = panelState.size ?? tab.rightPanelSize;
        if (
          nextOpen === tab.rightPanelOpen &&
          nextSize === tab.rightPanelSize
        ) {
          return tab;
        }

        changed = true;
        return {
          ...tab,
          rightPanelOpen: nextOpen,
          rightPanelSize: nextSize,
        };
      });
      const tabs = update(state.tabs);
      const workspaceTabs = tabId === DEFAULT_TAB_ID ? state.workspaceTabs
        : Object.fromEntries(Object.entries(state.workspaceTabs).map(([code, workspace]) => [code, { ...workspace, tabs: update(workspace.tabs) }]));
      return changed ? { tabs, workspaceTabs } : state;
    });
  },

  updateTab: (tabId, updates) => {
    set((state) => {
      const update = (tabs: TabItem[], workspaceCode: string | null) => tabs.map((tab) => {
        if (tab.id !== tabId) return tab;
        const next = { ...tab, ...updates };
        rememberTabWorkspace(next, workspaceCode);
        return next;
      });
      return {
        tabs: update(state.tabs, state.workspaceCode),
        workspaceTabs: Object.fromEntries(Object.entries(state.workspaceTabs).map(([code, workspace]) => [code, {
          ...workspace, tabs: update(workspace.tabs, code),
        }])),
      };
    });
  },

  clearAllTabs: () => {
    const removed = new Set(get().tabs.map((tab) => tab.id));
    const cachedTabsList = get().cachedTabsList.filter((tab) => !removed.has(tab.tabId));
    const defaultTab =
      get().tabs.find((tab) => tab.id === DEFAULT_TAB_ID) ?? createDefaultTab();
    set({
      tabs: [defaultTab],
      activeTabId: DEFAULT_TAB_ID,
      cachedTabsMap: new Map(cachedTabsList.map((tab) => [tab.tabId, tab])),
      cachedTabsList,
    });
  },

  resetAllTabs: () => {
    clearChatWorkspaces();
    set((state) => ({
      workspaceCode: null,
      workspaceTabs: {},
      pendingWorkspacePath: null,
      tabs: [createDefaultTab()],
      activeTabId: DEFAULT_TAB_ID,
      cachedTabsMap: new Map(),
      cachedTabsList: [],
      resetVersion: state.resetVersion + 1,
    }));
  },

  getTabByPath: (path) => {
    return get().tabs.find((t) => t.path === path);
  },

  getTabByActiveNav: (activeNav) => {
    return get().tabs.find((t) => t.activeNav === activeNav);
  },

  addToCache: (tabId, path, pageId) => {
    const state = get();

    // 如果已经在缓存中，检查是否需要更新访问时间（超过1秒才更新，避免频繁更新）
    if (state.cachedTabsMap.has(tabId)) {
      const cached = state.cachedTabsMap.get(tabId)!;
      const now = Date.now();
      const routeChanged = cached.path !== path || cached.pageId !== pageId;

      // 如果距离上次访问不到1秒且路由元数据未变化，不更新
      if (!routeChanged && now - cached.lastAccessTime < 1000) {
        return;
      }

      const newCachedTabsMap = new Map(state.cachedTabsMap);
      newCachedTabsMap.set(tabId, {
        ...cached,
        pageId,
        path,
        lastAccessTime: now,
      });
      const newCachedTabsList = Array.from(newCachedTabsMap.values());
      set({
        cachedTabsMap: newCachedTabsMap,
        cachedTabsList: newCachedTabsList,
      });
      return;
    }

    // 检查缓存数量是否超过限制
    const newCachedTabsMap = new Map(state.cachedTabsMap);

    if (newCachedTabsMap.size >= state.maxCachedTabs) {
      // 找到最久未访问的 tab 并移除
      let oldestTabId: string | null = null;
      let oldestTime = Date.now();

      newCachedTabsMap.forEach((info, id) => {
        if (id === DEFAULT_TAB_ID) return;
        if (info.lastAccessTime < oldestTime) {
          oldestTime = info.lastAccessTime;
          oldestTabId = id;
        }
      });

      if (oldestTabId) {
        newCachedTabsMap.delete(oldestTabId);
      }
    }

    // 添加新的缓存
    newCachedTabsMap.set(tabId, {
      tabId,
      path,
      pageId,
      lastAccessTime: Date.now(),
      revision: 0,
      workspaceCode: state.workspaceCode ?? undefined,
    });

    const newCachedTabsList = Array.from(newCachedTabsMap.values());
    set({ cachedTabsMap: newCachedTabsMap, cachedTabsList: newCachedTabsList });
  },

  removeFromCache: (tabId) => {
    set((state) => {
      const newCachedTabsMap = new Map(state.cachedTabsMap);
      newCachedTabsMap.delete(tabId);
      const newCachedTabsList = Array.from(newCachedTabsMap.values());
      return {
        cachedTabsMap: newCachedTabsMap,
        cachedTabsList: newCachedTabsList,
      };
    });
  },

  isTabCached: (tabId) => {
    return get().cachedTabsMap.has(tabId);
  },
}));
