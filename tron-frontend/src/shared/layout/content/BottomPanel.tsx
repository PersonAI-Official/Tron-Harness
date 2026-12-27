import { Maximize2, Minimize2, Plus, ChevronDown, Puzzle } from "lucide-react";
import { type Dispatch, type Ref, type SetStateAction, lazy, Suspense, useCallback, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLocation } from "react-router";

import { SlotOutlet, useCapabilityCatalog } from "@/domain/capability-ui";
import { buildCapabilityRouteInfo, localizeCapabilityText } from "@/domain/capability-pages/paths";

import { EditableTabs, type EditableTab } from "@/components/editable-tabs";
import { type EditableTabCloseRequest, type EditableTabEditInfo, OperateType } from "@/components/editable-tabs/types";
import { TerminalWorkspacePickerDialog } from "@/components/terminal/TerminalWorkspacePickerDialog";
import { resolveCurrentSessionWorkspaces } from "@/components/terminal/resolveSessionWorkspaces";
import { DropdownMenu, DropdownMenuContent, DropdownMenuGroup, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { ResizableHandle, ResizablePanel } from "@/components/ui/resizable";
import type { SessionWorkspace } from "@/domain/chat/model/SessionDirectoryContext";
import { closeAgentTerminal, openAgentTerminal, refreshAgentTerminals, syncRunningAgentTerminals, useAgentTerminals } from "@/domain/chat/terminal/store";
import { usePanel } from "@/shared/hooks/usePanel";

const Terminal = lazy(() => import("@/components/terminal"));
const AgentTerminalTab = lazy(() => import("@/domain/chat/terminal/AgentTerminalPanel")
  .then((module) => ({ default: module.AgentTerminalTab })));

const agentTabKey = (sessionCode: string, id: string) => `agent-terminal:${sessionCode}:${id}`;
const capabilityTabKey = (packId: string, surfaceId: string) => `capability:${packId}:${surfaceId}`;
const CAPABILITY_TAB_PREFIX = "capability:";

interface CapabilityBottomTab {
  packId: string;
  surfaceId: string;
}

interface CapabilityBottomCandidate {
  key: string;
  packId: string;
  surfaceId: string;
  title: string;
  order: number;
}

export interface BottomPanelHandle {
  open: () => void;
}

interface PendingWorkspacePicker {
  workspaces: SessionWorkspace[];
  openPanelAfterSelect: boolean;
  scopeKey: string;
}

interface ScopedManualTab {
  scopeKey: string;
  tab: EditableTab;
}

function buildTerminalScopeKey({
  sessionCode,
  workspaceCode,
  draftDirectoryCode,
  draftProjectCode,
}: {
  sessionCode?: string;
  workspaceCode?: string;
  draftDirectoryCode?: string;
  draftProjectCode?: string;
}): string {
  if (sessionCode) return `session:${sessionCode}`;
  if (draftDirectoryCode) return `draft-directory:${workspaceCode ?? ""}:${draftDirectoryCode}`;
  if (draftProjectCode) return `draft-project:${workspaceCode ?? ""}:${draftProjectCode}`;
  return `workspace:${workspaceCode ?? ""}`;
}

export default function BottomPanel({
  visible,
  changeBottomPanel,
  sessionCode,
  workspaceCode,
  draftDirectoryCode,
  draftProjectCode,
  ref,
}: {
  visible: boolean;
  changeBottomPanel?: Dispatch<SetStateAction<boolean>>;
  sessionCode?: string;
  workspaceCode?: string;
  draftDirectoryCode?: string;
  draftProjectCode?: string;
  ref?: Ref<BottomPanelHandle>;
}) {
  const { t, i18n } = useTranslation(["pages", "capability"]);
  const { packs } = useCapabilityCatalog();
  const location = useLocation();
  const capabilityRouteInfo = useMemo(
    () => buildCapabilityRouteInfo(location.pathname, location.search),
    [location.pathname, location.search],
  );
  const nextTabId = useRef(1);
  const nextCloseRequestId = useRef(1);
  const requestSeqRef = useRef(0);
  const openRequestAbortRef = useRef<AbortController | null>(null);
  const terminalScopeKey = useMemo(
    () => buildTerminalScopeKey({ sessionCode, workspaceCode, draftDirectoryCode, draftProjectCode }),
    [draftDirectoryCode, draftProjectCode, sessionCode, workspaceCode],
  );
  const [manualEntries, setManualEntries] = useState<ScopedManualTab[]>([]);
  const [activeKey, setActiveKey] = useState<string>();
  const [closeTabRequest, setCloseTabRequest] = useState<EditableTabCloseRequest | null>(null);
  const [pendingPicker, setPendingPicker] = useState<PendingWorkspacePicker | null>(null);
  const [maximized, setMaximized] = useState(false);
  const [agentSyncSession, setAgentSyncSession] = useState<string | null>(null);
  const restoreSizeRef = useRef<number | null>(null);
  const hasToggledMaximizeRef = useRef(false);
  // Scope for which the panel already considered auto-opening a terminal, so
  // losing the last tab (e.g. a capability pack being disabled) cannot trigger
  // an unexpected terminal.
  const autoTerminalScopeRef = useRef<string | null>(null);
  const session = useAgentTerminals((state) => sessionCode ? state.sessions[sessionCode] : undefined);
  const allAgentTerminals = useMemo(
    () => [...(session?.terminals ?? [])].sort((a, b) => Number(b.running) - Number(a.running)),
    [session?.terminals],
  );
  const [capabilityTabs, setCapabilityTabs] = useState<CapabilityBottomTab[]>([]);
  const capabilityCandidates = useMemo<CapabilityBottomCandidate[]>(
    () => packs
      .flatMap((pack) => pack.surfaces
        .filter((surface) => surface.slot === "bottom-panel.tab")
        .map((surface) => ({
          key: capabilityTabKey(pack.packId, surface.id),
          packId: pack.packId,
          surfaceId: surface.id,
          title: localizeCapabilityText(surface.title, i18n.language) || surface.id,
          order: surface.order ?? 100,
        })))
      .sort((left, right) => left.order - right.order),
    [packs, i18n.language],
  );
  const openCapabilityTab = useCallback((candidate: CapabilityBottomCandidate) => {
    setCapabilityTabs((current) => current.some((item) => item.packId === candidate.packId && item.surfaceId === candidate.surfaceId)
      ? current
      : [...current, { packId: candidate.packId, surfaceId: candidate.surfaceId }]);
    setActiveKey(candidate.key);
    changeBottomPanel?.(true);
  }, [changeBottomPanel]);

  const requestTabClose = useCallback((key: string) => {
    setCloseTabRequest({ id: nextCloseRequestId.current++, key });
  }, []);
  const createManualTab = useCallback((
    workspace?: SessionWorkspace | null,
    targetScopeKey = terminalScopeKey,
  ): EditableTab => {
    const key = `terminal-${nextTabId.current++}`;
    const label = workspace?.name ? `tron · ${workspace.name}` : "tron";
    const tab: EditableTab = {
      key,
      label,
      children: (
        <Suspense fallback={null}>
          <Terminal sessionCode={sessionCode ?? null} workingDirectory={workspace?.path ?? null} onExit={() => requestTabClose(key)} />
        </Suspense>
      ),
      closable: true,
    };
    setManualEntries((entries) => [...entries, { scopeKey: targetScopeKey, tab }]);
    if (targetScopeKey === terminalScopeKey) {
      setActiveKey(key);
    }
    return tab;
  }, [requestTabClose, sessionCode, terminalScopeKey]);

  const requestManualTerminal = useCallback(async ({ openPanelOnCreate }: { openPanelOnCreate: boolean }) => {
    openRequestAbortRef.current?.abort();
    const controller = new AbortController();
    openRequestAbortRef.current = controller;
    const requestId = ++requestSeqRef.current;
    const targetScopeKey = terminalScopeKey;

    try {
      const workspaces = await resolveCurrentSessionWorkspaces({
        sessionCode,
        workspaceCode,
        draftDirectoryCode,
        draftProjectCode,
        signal: controller.signal,
      });
      if (controller.signal.aborted || requestSeqRef.current !== requestId) return;
      if (workspaces.length > 1) {
        setPendingPicker({ workspaces, openPanelAfterSelect: openPanelOnCreate, scopeKey: targetScopeKey });
        return;
      }
      createManualTab(workspaces[0] ?? null, targetScopeKey);
      if (openPanelOnCreate) {
        changeBottomPanel?.(true);
      }
    } catch {
      if (!controller.signal.aborted && requestSeqRef.current === requestId) {
        createManualTab(null, targetScopeKey);
        if (openPanelOnCreate) {
          changeBottomPanel?.(true);
        }
      }
    } finally {
      if (openRequestAbortRef.current === controller) {
        openRequestAbortRef.current = null;
      }
    }
  }, [changeBottomPanel, createManualTab, draftDirectoryCode, draftProjectCode, sessionCode, terminalScopeKey, workspaceCode]);

  useEffect(() => () => {
    openRequestAbortRef.current?.abort();
  }, []);

  useEffect(() => {
    openRequestAbortRef.current?.abort();
    openRequestAbortRef.current = null;
    setPendingPicker(null);
  }, [terminalScopeKey]);

  useEffect(() => {
    const handleOpenManualTerminal = (event: Event) => {
      const detail = (event as CustomEvent<{
        name?: string;
        path?: string;
        directoryCode?: string | null;
      }>).detail;
      if (!detail?.path) return;
      createManualTab({
        name: detail.name || "tron",
        path: detail.path,
        directoryCode: detail.directoryCode ?? null,
        isPrimary: false,
      });
      changeBottomPanel?.(true);
    };
    window.addEventListener("tron:open-manual-terminal", handleOpenManualTerminal);
    return () => window.removeEventListener("tron:open-manual-terminal", handleOpenManualTerminal);
  }, [changeBottomPanel, createManualTab]);

  const agentTabs = useMemo<EditableTab[]>(() => {
    if (!sessionCode) return [];
    return (session?.tabs ?? []).map((id) => {
      const info = session?.terminals.find((item) => item.terminalId === id);
      const label = info
        ? `${info.command} · ${info.cwd.split(/[\\/]/).slice(-2).join("/")}`
        : `${t("agentTerminal.title")} · ${id.slice(0, 8)}`;
      const key = agentTabKey(sessionCode, id);
      return {
        key,
        label,
        children: (
          <Suspense fallback={null}>
            <AgentTerminalTab sessionCode={sessionCode} terminalId={id} visible={visible && activeKey === key} />
          </Suspense>
        ),
        closable: true,
      };
    });
  }, [activeKey, session?.tabs, session?.terminals, sessionCode, t, visible]);
  const scopedManualTabs = useMemo(
    () => manualEntries.filter((entry) => entry.scopeKey === terminalScopeKey).map((entry) => entry.tab),
    [manualEntries, terminalScopeKey],
  );
  const manualTabsForRender = useMemo<EditableTab[]>(
    () => manualEntries.map((entry) => (
      entry.scopeKey === terminalScopeKey
        ? entry.tab
        : { ...entry.tab, hidden: true }
    )),
    [manualEntries, terminalScopeKey],
  );
  const capabilityTabItems = useMemo<EditableTab[]>(() => {
    const candidates = new Map(capabilityCandidates.map((candidate) => [candidate.key, candidate]));
    return capabilityTabs.flatMap((tab) => {
      const key = capabilityTabKey(tab.packId, tab.surfaceId);
      const candidate = candidates.get(key);
      if (!candidate) return [];
      return [{
        key,
        label: candidate.title,
        closable: true,
        children: (
          <SlotOutlet
            name="bottom-panel.tab"
            packId={tab.packId}
            surfaceId={tab.surfaceId}
            active={visible && activeKey === key}
            route={capabilityRouteInfo}
          />
        ),
      }];
    });
  }, [activeKey, capabilityCandidates, capabilityRouteInfo, capabilityTabs, visible]);
  const capabilityCandidateKeys = useMemo(
    () => new Set(capabilityCandidates.map((candidate) => candidate.key)),
    [capabilityCandidates],
  );

  // Drop tabs whose pack was disabled/uninstalled so re-enabling the pack
  // cannot revive ghost tabs. If they were the only tabs, close the panel
  // instead of letting the auto-open effect create a terminal in their place.
  useEffect(() => {
    const next = capabilityTabs.filter((tab) => capabilityCandidateKeys.has(
      capabilityTabKey(tab.packId, tab.surfaceId),
    ));
    if (next.length === capabilityTabs.length) return;
    setCapabilityTabs(next);
    if (
      visible
      && next.length === 0
      && scopedManualTabs.length === 0
      && agentTabs.length === 0
      && !pendingPicker
      && !openRequestAbortRef.current
    ) {
      changeBottomPanel?.(false);
    }
  }, [agentTabs.length, capabilityCandidateKeys, capabilityTabs, changeBottomPanel, pendingPicker, scopedManualTabs.length, visible]);
  const visibleItems = useMemo(() => [...scopedManualTabs, ...agentTabs, ...capabilityTabItems], [agentTabs, capabilityTabItems, scopedManualTabs]);
  const items = useMemo(() => [...manualTabsForRender, ...agentTabs, ...capabilityTabItems], [agentTabs, capabilityTabItems, manualTabsForRender]);

  useImperativeHandle(ref, () => ({
    open() {
      if (scopedManualTabs.length || agentTabs.length || capabilityTabItems.length) {
        changeBottomPanel?.(true);
        return;
      }
      if (pendingPicker || openRequestAbortRef.current) return;
      void requestManualTerminal({ openPanelOnCreate: true });
    },
  }), [agentTabs.length, capabilityTabItems.length, changeBottomPanel, pendingPicker, requestManualTerminal, scopedManualTabs.length]);

  useEffect(() => {
    if (!visible) {
      setAgentSyncSession(null);
      autoTerminalScopeRef.current = null;
      return;
    }
    if (sessionCode && agentSyncSession !== sessionCode) return;
    if (scopedManualTabs.length || agentTabs.length || capabilityTabItems.length) {
      autoTerminalScopeRef.current = terminalScopeKey;
      return;
    }
    if (pendingPicker || openRequestAbortRef.current) return;
    if (autoTerminalScopeRef.current === terminalScopeKey) return;
    autoTerminalScopeRef.current = terminalScopeKey;
    void requestManualTerminal({ openPanelOnCreate: false });
  }, [agentSyncSession, agentTabs.length, capabilityTabItems.length, pendingPicker, requestManualTerminal, scopedManualTabs.length, sessionCode, terminalScopeKey, visible]);

  function handlePickerSelect(workspace: SessionWorkspace) {
    const shouldOpenPanel = pendingPicker?.openPanelAfterSelect ?? false;
    const targetScopeKey = pendingPicker?.scopeKey ?? terminalScopeKey;
    setPendingPicker(null);
    createManualTab(workspace, targetScopeKey);
    if (shouldOpenPanel) {
      changeBottomPanel?.(true);
    }
  }

  function handlePickerCancel() {
    setPendingPicker(null);
    if (visible && !scopedManualTabs.length && !agentTabs.length && !capabilityTabItems.length) {
      changeBottomPanel?.(false);
    }
  }

  useEffect(() => {
    if (sessionCode && session?.selected && session.selectionSeq > 0) {
      setActiveKey(agentTabKey(sessionCode, session.selected));
    }
  }, [sessionCode, session?.selected, session?.selectionSeq]);

  useEffect(() => {
    setActiveKey((current) => current && visibleItems.some((item) => item.key === current)
      ? current
      : visibleItems[0]?.key);
  }, [visibleItems]);

  useEffect(() => {
    if (!sessionCode || !visible) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try {
        await refreshAgentTerminals(sessionCode, controller.signal);
        if (!controller.signal.aborted) {
          syncRunningAgentTerminals(sessionCode);
        }
      } catch {
        if (!controller.signal.aborted) {
          useAgentTerminals.getState().update(sessionCode, (value) => ({
            ...value,
            error: t("agentTerminal.unavailable"),
          }));
        }
      } finally {
        if (!controller.signal.aborted) {
          setAgentSyncSession(sessionCode);
        }
      }
      if (!controller.signal.aborted) timer = setTimeout(refresh, 2000);
    };
    void refresh();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [sessionCode, t, visible]);

  const panel = usePanel({
    collapseThreshold: 120,
    initialSize: "25%",
    open: visible,
    onOpenChange: (open) => changeBottomPanel?.(open),
  });

  useEffect(() => {
    if (!visible) {
      setMaximized(false);
      restoreSizeRef.current = null;
      hasToggledMaximizeRef.current = false;
    }
  }, [visible]);

  useEffect(() => {
    if (!visible || !hasToggledMaximizeRef.current) return;
    const frame = window.requestAnimationFrame(() => {
      panel.panelRef.current?.resize(maximized ? "100%" : restoreSizeRef.current === null ? "25%" : `${restoreSizeRef.current}px`);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [maximized, panel.panelRef, visible]);

  function toggleMaximized() {
    if (!maximized) restoreSizeRef.current = panel.panelRef.current?.getSize().inPixels ?? null;
    hasToggledMaximizeRef.current = true;
    setMaximized((value) => !value);
  }

  function onChange(key: string | undefined) {
    setActiveKey(key);
  }

  function onEdit(action: OperateType, { key, remainingTabs }: EditableTabEditInfo) {
    if (action !== OperateType.Remove || !key) return;
    if (key.startsWith(CAPABILITY_TAB_PREFIX)) {
      setCapabilityTabs((current) => current.filter((item) => capabilityTabKey(item.packId, item.surfaceId) !== key));
    } else if (sessionCode && key.startsWith(`agent-terminal:${sessionCode}:`)) {
      closeAgentTerminal(sessionCode, key.slice(`agent-terminal:${sessionCode}:`.length));
    } else {
      setManualEntries((entries) => entries.filter((entry) => entry.tab.key !== key));
    }
    if (remainingTabs?.filter((tab) => !tab.hidden).length === 0) changeBottomPanel?.(false);
  }

  return (
    <>
      <ResizableHandle
        withHandle
        disabled={!panel.panelOpen || maximized}
        className={!panel.panelOpen || maximized ? "hidden" : ""}
        onPointerDown={panel.handlePanelPointerDown}
        onPointerMove={panel.handlePanelPointerMove}
        onPointerUp={panel.handlePanelPointerEnd}
        onPointerCancel={panel.handlePanelPointerEnd}
      />
      <ResizablePanel
        panelRef={panel.panelRef}
        className="border-t border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)]"
        collapsible
        collapsedSize={0}
        defaultSize={0}
        minSize={100}
        maxSize={maximized ? "100%" : "70%"}
        onResize={panel.panelResize}
        data-theme-part="app-bottom-sidebar"
        data-theme-anchor="panel"
      >
        <EditableTabs
          items={items}
          activeKey={activeKey}
          createTab={() => createManualTab()}
          closeTabRequest={closeTabRequest}
          onChange={onChange}
          onEdit={onEdit}
          keepMounted
          preserveInternalTabs={false}
          renderAddTrigger={() => (
            <>
              {capabilityCandidates.length > 0 ? (
                <DropdownMenu>
                  <DropdownMenuTrigger
                    render={
                      <button
                        type="button"
                        aria-label={t("agentTerminal.newTab")}
                        title={t("agentTerminal.newTab")}
                        className="shrink-0 rounded p-1 hover:bg-background"
                      >
                        <Plus aria-hidden="true" size={16} />
                      </button>
                    }
                  />
                  <DropdownMenuContent align="start" side="top" className="w-max max-w-[min(80vw,32rem)]">
                    <DropdownMenuItem onClick={() => void requestManualTerminal({ openPanelOnCreate: false })}>
                      <span>{t("agentTerminal.newTab")}</span>
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                    <DropdownMenuGroup>
                      <DropdownMenuLabel>{t("capability:settings.extensionsGroup")}</DropdownMenuLabel>
                      {capabilityCandidates.map((candidate) => (
                        <DropdownMenuItem key={candidate.key} onClick={() => openCapabilityTab(candidate)} title={candidate.title}>
                          <Puzzle aria-hidden="true" size={14} />
                          <span className="truncate">{candidate.title}</span>
                        </DropdownMenuItem>
                      ))}
                    </DropdownMenuGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : (
                <button
                  type="button"
                  aria-label={t("agentTerminal.newTab")}
                  title={t("agentTerminal.newTab")}
                  className="shrink-0 rounded p-1 hover:bg-background"
                  onClick={() => void requestManualTerminal({ openPanelOnCreate: false })}
                >
                  <Plus aria-hidden="true" size={16} />
                </button>
              )}
              {sessionCode && allAgentTerminals.length > 0 ? (
                <DropdownMenu>
                  <DropdownMenuTrigger
                    render={
                      <button type="button" className="flex max-w-48 shrink-0 items-center gap-1 rounded border bg-background px-2 py-1 text-xs hover:bg-accent" aria-label={t("agentTerminal.open")}>
                        <span className="truncate">{t("agentTerminal.open")}</span>
                        <ChevronDown aria-hidden="true" size={14} />
                      </button>
                    }
                  />
                  <DropdownMenuContent align="start" side="top" className="w-max max-w-[min(80vw,32rem)]">
                    {allAgentTerminals.map((item) => (
                      <DropdownMenuItem key={item.terminalId} onClick={() => openAgentTerminal(sessionCode, item.terminalId)} title={`${item.command} · ${item.cwd}`}>
                        <span className={`mr-1.5 inline-block size-1.5 shrink-0 rounded-full ${item.running ? "bg-emerald-500" : "bg-muted-foreground/50"}`} aria-hidden="true" />
                        <span className="truncate">{item.command} · {item.cwd}</span>
                        <span className="ml-2 shrink-0 text-[10px] text-muted-foreground">
                          {t(item.running ? "agentTerminal.running" : "agentTerminal.exited")}
                        </span>
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : null}
            </>
          )}
          renderTrailingAction={() => (
            <button
              type="button"
              aria-label={t(maximized ? "agentTerminal.restorePanel" : "agentTerminal.maximizePanel")}
              title={t(maximized ? "agentTerminal.restorePanel" : "agentTerminal.maximizePanel")}
              className="shrink-0 rounded p-1 text-muted-foreground hover:bg-background hover:text-foreground"
              onClick={toggleMaximized}
            >
              {maximized ? <Minimize2 aria-hidden="true" size={16} /> : <Maximize2 aria-hidden="true" size={16} />}
            </button>
          )}
        />
      </ResizablePanel>
      <TerminalWorkspacePickerDialog
        open={Boolean(pendingPicker)}
        workspaces={pendingPicker?.workspaces ?? []}
        onSelect={handlePickerSelect}
        onCancel={handlePickerCancel}
      />
    </>
  );
}
