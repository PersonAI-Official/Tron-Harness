import { Archive, Copy, Folder, FolderInput, LoaderCircle, MessageCircleQuestion, Pencil, Pin, PinOff, Trash2 } from "lucide-react";
import { memo, useEffect, useState } from "react";
import { Link } from "react-router";
import { useTranslation } from "react-i18next";
import { archiveChatSession, deleteChatSession, restoreChatSession, updateChatSession } from "@/domain/chat/hooks";
import type { ChatSession } from "@/domain/chat/model";
import { moveChatSession, setChatWorkingDirectory } from "@/domain/chat/api/sessionLocationApi";
import { listDirectories, type DirectoryRecord } from "@/domain/directory/api/directoryApi";
import { fetchProjects, type ProjectRecord } from "@/domain/project";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { Button } from "@/components/ui/button";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuTrigger } from "@/components/ui/context-menu";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { toastManager, useToast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/shared/lib/utils";
import { useTabStore } from "@/store/tabStore";
import ActionButton from "./ActionButton";
import { useSessionActivity } from "../hooks/useSessionActivity";
import { SidebarDropIndicator, useSidebarSortableItem } from "../hooks/useSidebarDragSort";
import Item from "./Item";

const MessageItem = ({
  active, onRemovePin, onTogglePin, pinned, session, dragScope, siblingCodes, onReorder,
}: {
  active: boolean;
  onNavigate: (path: string) => void;
  onRemovePin: () => void;
  onTogglePin: () => void;
  pinned: boolean;
  session: ChatSession;
  dragScope?: string;
  siblingCodes?: readonly string[];
  onReorder?: (sessionCodes: string[]) => void;
}) => {
  const { isDragging, dropEdge, dragHandleProps, dropContainerProps } = useSidebarSortableItem({
    scope: dragScope,
    id: session.sessionCode,
    siblingIds: siblingCodes,
    onReorder,
  });
  const [menuOpen, setMenuOpen] = useState(false);
  const toast = useToast();
  const { t } = useTranslation("shell");
  const [pendingAction, setPendingAction] = useState<"archive" | "delete" | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [renameTitle, setRenameTitle] = useState(session.title);
  const [renaming, setRenaming] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [locationDialog, setLocationDialog] = useState<"move" | "directory" | null>(null);
  const { rowRef, running, awaitingInput } = useSessionActivity(
    session, menuOpen || deleteOpen || Boolean(locationDialog),
  );
  const [locationPending, setLocationPending] = useState(false);
  const [locationLoading, setLocationLoading] = useState(false);
  const [locationError, setLocationError] = useState("");
  const [topics, setTopics] = useState<ProjectRecord[]>([]);
  const [directories, setDirectories] = useState<DirectoryRecord[]>([]);
  const sessionParams = new URLSearchParams({ sessionCode: session.sessionCode });
  if (session.workspaceCode) sessionParams.set("workspaceCode", session.workspaceCode);
  const sessionPath = `/chats?${sessionParams}`;

  useEffect(() => {
    if (!locationDialog || !session.workspaceCode) return;
    let live = true;
    setLocationLoading(true); setLocationError("");
    const request = locationDialog === "move" ? fetchProjects(session.workspaceCode) : listDirectories(session.workspaceCode);
    request.then((items) => {
      if (!live) return;
      if (locationDialog === "move") setTopics(items as ProjectRecord[]);
      else setDirectories(items as DirectoryRecord[]);
    }).catch((reason: unknown) => { if (live) setLocationError(reason instanceof Error ? reason.message : t("shell:chatSidebar.session.locationFailed")); })
      .finally(() => { if (live) setLocationLoading(false); });
    return () => { live = false; };
  }, [locationDialog, session.workspaceCode, t]);

  async function changeLocation(value: string | null) {
    if (!locationDialog || !session.workspaceCode || locationPending || running) return;
    setLocationPending(true);
    try {
      const updated = locationDialog === "move"
        ? await moveChatSession(session.sessionCode, session.workspaceCode, value)
        : await setChatWorkingDirectory(session.sessionCode, session.workspaceCode, value);
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", { detail: { session: updated } }));
      window.dispatchEvent(new CustomEvent("tron:topic-location-changed", { detail: { oldProjectCode: session.projectCode, projectCode: updated.projectCode } }));
      window.dispatchEvent(new Event("tron:project-created"));
      setLocationDialog(null);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.locationFailed"));
    } finally { setLocationPending(false); }
  }

  async function archive() {
    if (pendingAction || running) return;
    setPendingAction("archive");
    try {
      await archiveChatSession(session.sessionCode);
      // Archiving unmounts this row; keep undo state with the toast itself.
      let undoPending = false;
      let restored = false;
      const undoAction = {
        children: t("shell:chatSidebar.session.undoArchive"),
        onClick: () => { void undoArchive(); },
      };
      const toastId = toastManager.add({
        type: "success",
        title: session.title,
        description: t("shell:chatSidebar.session.archived"),
        timeout: 8000,
        actionProps: undoAction,
      });
      async function undoArchive() {
        if (undoPending || restored) return;
        undoPending = true;
        toastManager.update(toastId, {
          type: "loading",
          description: t("shell:chatSidebar.session.restoring"),
          timeout: 0,
          actionProps: { children: undoAction.children, disabled: true },
        });
        try {
          await restoreChatSession(session.sessionCode);
          restored = true;
          toastManager.update(toastId, {
            type: "success",
            description: t("shell:chatSidebar.session.restored"),
            timeout: 3000,
            actionProps: undefined,
          });
        } catch (error) {
          toastManager.update(toastId, {
            type: "error",
            description: error instanceof Error ? error.message : t("shell:chatSidebar.session.restoreFailed"),
            timeout: 8000,
            actionProps: undoAction,
          });
        } finally {
          undoPending = false;
        }
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.archiveFailed"));
    } finally {
      setPendingAction(null);
    }
  }

  async function remove() {
    if (pendingAction || running) return;
    setPendingAction("delete");
    try {
      await deleteChatSession(session.sessionCode);
      onRemovePin();
      setDeleteOpen(false);
      toast.success(t("shell:chatSidebar.session.deleted"));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.deleteFailed"));
    } finally {
      setPendingAction(null);
    }
  }

  async function rename() {
    const title = renameTitle.trim();
    if (!title || renaming || title === session.title) {
      if (title === session.title) setRenameOpen(false);
      return;
    }
    setRenaming(true);
    try {
      const updated = await updateChatSession(session.sessionCode, { title });
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", { detail: { session: updated } }));
      const tabStore = useTabStore.getState();
      const sessionTab = tabStore.getAllTabs().find((tab) => tab.activeNav === `chat-session:${session.sessionCode}`);
      if (sessionTab) tabStore.updateTab(sessionTab.id, { title: updated.title });
      setRenameOpen(false);
      toast.success(t("shell:chatSidebar.session.renamed"));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.renameFailed"));
    } finally {
      setRenaming(false);
    }
  }

  async function copySessionId() {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(session.sessionCode);
      } else {
        const textarea = document.createElement("textarea");
        textarea.value = session.sessionCode;
        textarea.style.position = "fixed";
        textarea.style.left = "-9999px";
        document.body.appendChild(textarea);
        textarea.select();
        const copied = document.execCommand("copy");
        textarea.remove();
        if (!copied) throw new Error("Clipboard copy failed");
      }
      toast.success(t("shell:chatSidebar.session.idCopied"));
    } catch {
      toast.error(t("shell:chatSidebar.session.copyFailed"));
    }
  }

  const contextMenuItemClassName = "gap-1.5 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4";

  return (
    <>
      <ContextMenu onOpenChange={setMenuOpen}>
        <ContextMenuTrigger className="block w-full text-left">
          <div ref={rowRef} className={cn("relative", isDragging && "opacity-50")} {...dropContainerProps}>
            <SidebarDropIndicator edge={dropEdge} />
            <Item
              className={cn("group/session relative flex h-auto min-h-11 min-w-0 items-center py-2 pl-3", active && "bg-sidebar-accent text-sidebar-accent-foreground")}
              {...dragHandleProps}
              left={
                <Link
                  to={sessionPath}
                  draggable={false}
                  title={session.title}
                  className="flex min-w-0 flex-1 items-center gap-1.5 text-base"
                  onClick={(event) => {
                    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
                    if (session.workspaceCode && useTabStore.getState().workspaceCode !== session.workspaceCode) return;
                    const path = sessionPath;
                    useTabStore.getState().addTab({ title: session.title, path, closable: true, activeNav: `chat-session:${session.sessionCode}` });
                  }}
                >
                  {pinned ? <Pin size={12} className="shrink-0 opacity-70" aria-label={t("shell:chatSidebar.session.pinned")} /> : null}
                  {awaitingInput ? (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <span className="flex shrink-0 text-[var(--color-warning)]" role="img" aria-label={t("shell:chatSidebar.session.awaitingInput")}>
                            <MessageCircleQuestion size={16} aria-hidden="true" />
                          </span>
                        }
                      />
                      <TooltipContent>{t("shell:chatSidebar.session.awaitingInput")}</TooltipContent>
                    </Tooltip>
                  ) : running ? <LoaderCircle aria-label={t("common:status.running", "Running")} size={16} className="shrink-0 animate-spin" /> : null}
                  <span className="min-w-0 line-clamp-2 break-words leading-snug" style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}>{session.title}</span>
                </Link>
              }
              right={
                <div
                  data-no-drag="true"
                  className={cn(
                    "pointer-events-none flex h-full shrink-0 items-center pl-1 opacity-0 transition-opacity",
                    "group-hover/session:pointer-events-auto group-hover/session:opacity-100",
                    "group-focus-within/session:pointer-events-auto group-focus-within/session:opacity-100",
                    "[@media(hover:none)]:pointer-events-auto [@media(hover:none)]:opacity-100",
                  )}
                >
                  <ActionButton
                    needHover
                    disabled={running || Boolean(pendingAction)}
                    className="size-6 justify-center rounded hover:bg-sidebar-accent disabled:pointer-events-none disabled:opacity-40"
                    onClick={(event) => {
                      event.preventDefault();
                      event.stopPropagation();
                      void archive();
                    }}
                    aria-label={t("common:actions.archive", "Archive")}
                  >
                    <Archive size={16} aria-hidden="true" />
                  </ActionButton>
                </div>
              }
            />
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent className="min-w-44">
          <ContextMenuItem className={contextMenuItemClassName} onClick={onTogglePin}>
            {pinned ? <PinOff aria-hidden="true" /> : <Pin aria-hidden="true" />}
            {t(pinned ? "shell:chatSidebar.session.unpin" : "shell:chatSidebar.session.pin")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} onClick={() => { setRenameTitle(session.title); setRenameOpen(true); }}>
            <Pencil aria-hidden="true" />{t("shell:chatSidebar.session.rename")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} disabled={running || !session.workspaceCode} onClick={() => setLocationDialog("move")}>
            <FolderInput aria-hidden="true" />{t("shell:chatSidebar.session.move")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} disabled={running || !session.workspaceCode} onClick={() => setLocationDialog("directory")}>
            <Folder aria-hidden="true" />{t("shell:chatSidebar.session.workingDirectory")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} onClick={() => void copySessionId()}>
            <Copy aria-hidden="true" />{t("shell:chatSidebar.session.copyId")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} disabled={running || Boolean(pendingAction)} onClick={() => void archive()}>
            <Archive aria-hidden="true" />{t("common:actions.archive", "Archive")}
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem
            className={cn(contextMenuItemClassName, "text-destructive focus:bg-destructive/10 focus:text-destructive dark:focus:bg-destructive/20")}
            disabled={running || Boolean(pendingAction)}
            onClick={() => setDeleteOpen(true)}
          >
            <Trash2 aria-hidden="true" />{t("shell:chatSidebar.session.delete")}
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      <Dialog open={renameOpen} onOpenChange={setRenameOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader><DialogTitle>{t("shell:chatSidebar.session.rename")}</DialogTitle></DialogHeader>
          <form onSubmit={(event) => { event.preventDefault(); void rename(); }}>
            <Input autoFocus aria-label={t("shell:chatSidebar.session.title")} value={renameTitle} maxLength={200} onChange={(event) => setRenameTitle(event.target.value)} />
            <DialogFooter className="mt-5">
              <Button type="button" variant="ghost" onClick={() => setRenameOpen(false)} disabled={renaming}>{t("shell:chatSidebar.project.cancel")}</Button>
              <Button type="submit" disabled={!renameTitle.trim() || renaming}>{t("shell:chatSidebar.session.save")}</Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
      <Dialog open={Boolean(locationDialog)} onOpenChange={(open) => { if (!open && !locationPending) setLocationDialog(null); }}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader><DialogTitle>{t(locationDialog === "move" ? "shell:chatSidebar.session.move" : "shell:chatSidebar.session.workingDirectory")}</DialogTitle></DialogHeader>
          <p className="text-sm text-muted-foreground">{t(locationDialog === "move" ? "shell:chatSidebar.session.moveDescription" : "shell:chatSidebar.session.directoryDescription")}</p>
          {locationLoading ? <p className="text-sm text-muted-foreground">{t("shell:chatSidebar.loading")}</p> : null}
          {locationError ? <p role="alert" className="text-sm text-destructive">{locationError}</p> : null}
          {!locationLoading && !locationError ? <div className="max-h-72 space-y-1 overflow-y-auto">
            {locationDialog === "move" ? <>
              <Button variant="ghost" className="w-full justify-start" disabled={locationPending || (!session.projectCode && !session.directoryCode)} onClick={() => void changeLocation(null)}>{t("shell:chatSidebar.session.quickChats")}</Button>
              {topics.map((topic) => <Button key={topic.projectCode} variant="ghost" className="w-full justify-start" disabled={locationPending || session.projectCode === topic.projectCode} onClick={() => void changeLocation(topic.projectCode)}>{topic.name}</Button>)}
            </> : <>
              {!session.directoryCode ? <Button variant="ghost" className="w-full justify-start" disabled={locationPending || !session.workingDirectoryCode} onClick={() => void changeLocation(null)}>{t("shell:chatSidebar.session.noDirectory")}</Button> : null}
              {directories.map((directory) => <Button key={directory.directoryCode} variant="ghost" className="h-auto w-full justify-start py-2 text-left" disabled={locationPending || !directory.available || (session.workingDirectoryCode ?? session.directoryCode) === directory.directoryCode} onClick={() => void changeLocation(directory.directoryCode)}><span className="min-w-0"><span className="block truncate">{directory.name}</span><span className="block truncate text-xs text-muted-foreground">{directory.path}</span></span></Button>)}
            </>}
          </div> : null}
          <DialogFooter><Button variant="outline" disabled={locationPending} onClick={() => setLocationDialog(null)}>{t("shell:chatSidebar.project.cancel")}</Button></DialogFooter>
        </DialogContent>
      </Dialog>
      <ConfirmDialog
        open={deleteOpen}
        pending={pendingAction === "delete"}
        title={t("shell:chatSidebar.session.deleteTitle")}
        description={t("shell:chatSidebar.session.deleteDescription", { name: session.title })}
        cancelText={t("shell:chatSidebar.project.cancel")}
        confirmText={t("shell:chatSidebar.session.delete")}
        onCancel={() => setDeleteOpen(false)}
        onConfirm={() => void remove()}
      />
    </>
  );
};

export default memo(MessageItem);
