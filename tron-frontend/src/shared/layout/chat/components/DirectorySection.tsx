import { Folder, FolderOpen, Plus } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuTrigger } from "@/components/ui/context-menu";
import { useToast } from "@/components/ui/toast";
import type { ChatSession } from "@/domain/chat/model";
import { notifyArchivedChatSessions } from "@/domain/chat/hooks/useChatSessionGroupList";
import { archiveDirectory, archiveDirectorySessions, deleteDirectory, reorderDirectories, type DirectoryRecord } from "@/domain/directory/api/directoryApi";
import { useDirectories } from "@/domain/directory/hooks/useDirectories";
import { cn } from "@/shared/lib/utils";
import { useCreateChatTab } from "../hooks/useCreateChatTab";
import { sortPinnedSessions, splitPinnedSessionIds } from "../hooks/usePinnedSessionCodes";
import { SidebarDropIndicator, useSidebarSortableItem } from "../hooks/useSidebarDragSort";
import { readSidebarExpandState, useSidebarExpandState } from "../hooks/useSidebarExpandState";
import ActionButton from "./ActionButton";
import { DirectoryEditDialog } from "./DirectoryEditDialog";
import Item from "./Item";
import MessageItem from "./MessageItem";
import { SectionHeader } from "./SectionHeader";

interface DirectorySectionProps {
  label: string;
  onAdd: () => void;
  adding: boolean;
  workspaceCode: string;
  sessions: Map<string, ChatSession[]>;
  activeSessionCode: string;
  pinnedSessionCodes: string[];
  onNavigate: (path: string) => void;
  onToggleSessionPin: (code: string) => void;
  onRemoveSessionPin: (code: string) => void;
  onReorderSessions: (containerKey: string, sessionCodes: string[]) => void;
}

type TreeNode = { directory: DirectoryRecord; children: TreeNode[] };

function subtreeCodes(node: TreeNode): string[] {
  return [node.directory.directoryCode, ...node.children.flatMap(subtreeCodes)];
}

function makeTree(items: DirectoryRecord[]): TreeNode[] {
  const nodes = new Map(items.map((directory) => [directory.directoryCode, { directory, children: [] as TreeNode[] }]));
  const roots: TreeNode[] = [];
  items.forEach((directory) => {
    const node = nodes.get(directory.directoryCode)!;
    const parent = directory.parentDirectoryCode ? nodes.get(directory.parentDirectoryCode) : undefined;
    if (parent) parent.children.push(node);
    else roots.push(node);
  });
  return roots;
}

export function DirectorySection(props: DirectorySectionProps) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const { items, loading, error, refresh, applyOrder, restoreItems } = useDirectories(props.workspaceCode);
  const tree = useMemo(() => makeTree(items), [items]);
  const rootCodes = useMemo(() => tree.map((node) => node.directory.directoryCode), [tree]);
  const [open, setOpen] = useSidebarExpandState(`directorySection:${props.workspaceCode}:open`, true);
  const [toggleAllState, setToggleAllState] = useState<{ open: boolean; version: number }>(() => ({
    open: readSidebarExpandState(`directorySection:${props.workspaceCode}:allExpanded`, true),
    version: 0,
  }));
  const [, setAllExpandedStored] = useSidebarExpandState(`directorySection:${props.workspaceCode}:allExpanded`, true);
  const handleToggleAll = useCallback(() => {
    setToggleAllState((prev) => {
      const nextOpen = !prev.open;
      setAllExpandedStored(nextOpen);
      if (nextOpen) setOpen(true);
      return { open: nextOpen, version: prev.version + 1 };
    });
  }, [setAllExpandedStored, setOpen]);

  const handleReorderDirectories = useCallback(async (nextCodes: string[]) => {
    if (!props.workspaceCode) return;
    const snapshot = items;
    applyOrder(nextCodes);
    try {
      await reorderDirectories(props.workspaceCode, nextCodes);
    } catch (reason) {
      restoreItems(snapshot);
      toast.error(reason instanceof Error ? reason.message : t("chatSidebar.directory.reorderFailed"));
    }
  }, [applyOrder, items, props.workspaceCode, restoreItems, t, toast]);

  return (
    <section>
      <SectionHeader
        label={props.label}
        open={open}
        onToggle={() => setOpen((value) => !value)}
        onCreate={props.onAdd}
        createDisabled={!props.workspaceCode || props.adding}
        createLabel={t("chatSidebar.directory.add")}
        shortcutAction="newDirectory"
        allExpanded={toggleAllState.open}
        onToggleAll={handleToggleAll}
        toggleAllDisabled={tree.length === 0}
      />
      {open && loading && !items.length ? <p className="px-2 text-sm opacity-50">{t("chatSidebar.loading")}</p> : null}
      {open && error ? <button type="button" className="px-2 text-left text-sm text-destructive" onClick={refresh}>{t("chatSidebar.directory.loadFailed")}</button> : null}
      {open ? tree.map((node) => (
        <DirectoryNode
          key={node.directory.directoryCode}
          node={node}
          dragScope="directory:root"
          siblingDirectoryCodes={rootCodes}
          onReorderDirectories={handleReorderDirectories}
          toggleAllState={toggleAllState}
          {...props}
          refresh={refresh}
        />
      )) : null}

    </section>
  );
}

function DirectoryNode({
  node,
  dragScope,
  siblingDirectoryCodes,
  onReorderDirectories,
  toggleAllState,
  refresh,
  ...props
}: DirectorySectionProps & {
  node: TreeNode;
  dragScope: string;
  siblingDirectoryCodes: string[];
  onReorderDirectories: (directoryCodes: string[]) => void;
  toggleAllState: { open: boolean; version: number };
  refresh: () => void;
}) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const directory = node.directory;
  const [open, setOpen] = useSidebarExpandState(`directory:${directory.directoryCode}:open`, toggleAllState.open);
  useEffect(() => {
    if (toggleAllState.version > 0) {
      setOpen(toggleAllState.open);
    }
  }, [toggleAllState.open, toggleAllState.version, setOpen]);
  const [editOpen, setEditOpen] = useState(false);
  const [archiveSessionsOpen, setArchiveSessionsOpen] = useState(false);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const { create } = useCreateChatTab(directory.workspaceCode, undefined, directory.directoryCode);
  const Icon = open ? FolderOpen : Folder;
  const sessions = props.sessions.get(directory.directoryCode) ?? [];
  const orderedSessions = useMemo(
    () => sortPinnedSessions(sessions, props.pinnedSessionCodes),
    [sessions, props.pinnedSessionCodes],
  );
  const { pinnedSet, pinnedIds, unpinnedIds } = useMemo(
    () => splitPinnedSessionIds(orderedSessions, props.pinnedSessionCodes),
    [orderedSessions, props.pinnedSessionCodes],
  );
  const childDirectoryCodes = useMemo(
    () => node.children.map((child) => child.directory.directoryCode),
    [node.children],
  );
  const { isDragging, dropEdge, dragHandleProps, dropContainerProps } = useSidebarSortableItem({
    scope: dragScope,
    id: directory.directoryCode,
    siblingIds: siblingDirectoryCodes,
    onReorder: onReorderDirectories,
  });
  const containerKey = `directory:${directory.directoryCode}`;
  const handleSessionReorder = useCallback(
    (nextCodes: string[]) => props.onReorderSessions(containerKey, nextCodes),
    [containerKey, props.onReorderSessions],
  );

  async function copyPath() {
    try {
      await navigator.clipboard.writeText(directory.path);
      toast.success(t("chatSidebar.directory.pathCopied"));
    } catch { toast.error(t("chatSidebar.directory.copyFailed")); }
  }

  async function mutate(action: "archiveSessions" | "archive" | "delete") {
    if (pending) return;
    setPending(true);
    try {
      const archived = await (
        action === "delete"
          ? deleteDirectory(directory.directoryCode)
          : action === "archive"
            ? archiveDirectory(directory.directoryCode)
            : archiveDirectorySessions(directory.directoryCode)
      );
      notifyArchivedChatSessions(
        archived.sessionCodes,
        action === "archiveSessions" ? undefined : { directoryCodes: subtreeCodes(node) },
      );
      setArchiveSessionsOpen(false);
      setArchiveOpen(false);
      setDeleteOpen(false);
      if (action === "archiveSessions") {
        toast.success(t("chatSidebar.directory.archiveSessionsSuccess"));
      }
      window.dispatchEvent(new Event("tron:directories-changed"));
      window.dispatchEvent(new Event("tron:project-created"));
    } catch (reason) {
      const fallbackKey = action === "delete"
        ? "chatSidebar.directory.deleteFailed"
        : action === "archive"
          ? "chatSidebar.directory.archiveFailed"
          : "chatSidebar.directory.archiveSessionsFailed";
      toast.error(reason instanceof Error ? reason.message : t(fallbackKey));
      window.dispatchEvent(new Event("tron:project-created"));
    } finally { setPending(false); }
  }

  return (
    <section
      className={cn("relative", isDragging && "opacity-50")}
      {...dropContainerProps}
    >
      <SidebarDropIndicator edge={dropEdge} />
      <ContextMenu>
        <ContextMenuTrigger className="block w-full text-left">
          <Item
            style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}
            className="group/directory flex h-auto min-h-[2em] py-[0.25em] min-w-0 items-center gap-1 pl-2"
            {...dragHandleProps}
            left={
              <Tooltip><TooltipTrigger render={<button type="button" aria-expanded={open} className="flex min-w-0 flex-1 items-center gap-2 truncate text-left text-muted-foreground group-hover/directory:text-foreground transition-colors" onClick={() => setOpen((value) => !value)}>
                <Icon size={16} className="shrink-0" aria-hidden="true" /><span className="truncate" style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}>{directory.name}</span>{!directory.available ? <span className="text-xs opacity-60">{t("chatSidebar.directory.unavailable")}</span> : null}
              </button>} /><TooltipContent side="bottom" align="start" sideOffset={8} className="max-w-sm break-all">{directory.path}</TooltipContent></Tooltip>
            }
            right={
              <div data-no-drag="true" className="flex shrink-0 items-center gap-2 opacity-0 pointer-events-none group-hover/directory:opacity-100 group-hover/directory:pointer-events-auto group-focus-within/directory:opacity-100 group-focus-within/directory:pointer-events-auto [@media(hover:none)]:opacity-100 [@media(hover:none)]:pointer-events-auto">
                <ActionButton aria-label={t("chatSidebar.directory.newChat", { name: directory.name })} onClick={() => create()}><Plus size={15} aria-hidden="true" /></ActionButton>
              </div>
            }
          />
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem onClick={() => setEditOpen(true)}>{t("chatSidebar.directory.edit")}</ContextMenuItem>
          <ContextMenuItem onClick={() => void copyPath()}>{t("chatSidebar.directory.copyPath")}</ContextMenuItem>
          <ContextMenuItem disabled={pending} onClick={() => setArchiveSessionsOpen(true)}>{t("chatSidebar.directory.archiveSessions")}</ContextMenuItem>
          <ContextMenuItem disabled={pending} onClick={() => setArchiveOpen(true)}>{t("chatSidebar.directory.archive")}</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem
            className="text-destructive focus:bg-destructive/10 focus:text-destructive dark:focus:bg-destructive/20"
            disabled={pending}
            onClick={() => setDeleteOpen(true)}
          >
            {t("chatSidebar.directory.delete")}
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      {open ? <div className="flex flex-col gap-1 pl-3">
        {node.children.map((child) => (
          <DirectoryNode
            key={child.directory.directoryCode}
            node={child}
            dragScope={`directory:child:${directory.directoryCode}`}
            siblingDirectoryCodes={childDirectoryCodes}
            onReorderDirectories={onReorderDirectories}
            toggleAllState={toggleAllState}
            {...props}
            refresh={refresh}
          />
        ))}
        {orderedSessions.map((session) => {
          const sessionPinned = pinnedSet.has(session.sessionCode);
          return (
            <MessageItem
              key={session.sessionCode}
              session={session}
              active={props.activeSessionCode === session.sessionCode}
              onNavigate={props.onNavigate}
              pinned={sessionPinned}
              dragScope={`session:${containerKey}:${sessionPinned ? "pinned" : "unpinned"}`}
              siblingCodes={sessionPinned ? pinnedIds : unpinnedIds}
              onReorder={handleSessionReorder}
              onTogglePin={() => props.onToggleSessionPin(session.sessionCode)}
              onRemovePin={() => props.onRemoveSessionPin(session.sessionCode)}
            />
          );
        })}
      </div> : null}
      <DirectoryEditDialog directory={directory} open={editOpen} onOpenChange={setEditOpen} />
      <ConfirmDialog open={archiveSessionsOpen} pending={pending} title={t("chatSidebar.directory.archiveSessionsTitle")} description={t("chatSidebar.directory.archiveSessionsDescription", { name: directory.name })} cancelText={t("chatSidebar.directory.cancel")} confirmText={t("chatSidebar.directory.archiveSessions")} onCancel={() => setArchiveSessionsOpen(false)} tone="default" onConfirm={() => void mutate("archiveSessions")} />
      <ConfirmDialog open={archiveOpen} pending={pending} title={t("chatSidebar.directory.archiveTitle")} description={t("chatSidebar.directory.archiveDescription", { name: directory.name })} cancelText={t("chatSidebar.directory.cancel")} confirmText={t("chatSidebar.directory.archive")} onCancel={() => setArchiveOpen(false)} tone="default" onConfirm={() => void mutate("archive")} />
      <ConfirmDialog open={deleteOpen} pending={pending} title={t("chatSidebar.directory.deleteTitle")} description={t("chatSidebar.directory.deleteDescription", { name: directory.name })} cancelText={t("chatSidebar.directory.cancel")} confirmText={t("chatSidebar.directory.delete")} onCancel={() => setDeleteOpen(false)} onConfirm={() => void mutate("delete")} />
    </section>
  );
}
