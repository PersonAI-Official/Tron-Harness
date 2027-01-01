import { Archive, CircleAlert, Copy, Download, FolderInput, LoaderCircle, MessageCircleQuestion, Pencil, Pin, PinOff, Puzzle, ShieldAlert, Trash2 } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useState } from "react";
import { Link } from "react-router";
import { useTranslation } from "react-i18next";
import { archiveChatSession, deleteChatSession, restoreChatSession, updateChatSession } from "@/domain/chat/hooks";
import type { ChatSession } from "@/domain/chat/model";
import { exportChatSessionToMarkdown } from "@/domain/chat/api/sessionExport";
import { moveChatSession, type ChatSessionMoveTarget } from "@/domain/chat/api/sessionLocationApi";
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
import { useTheme } from "@/shared/theme/ThemeProvider";
import { useTabStore } from "@/store/tabStore";
import ActionButton from "./ActionButton";
import { useSessionActivity, type SessionVisualStatus } from "../hooks/useSessionActivity";
import { SidebarDropIndicator, useSidebarSortableItem } from "../hooks/useSidebarDragSort";
import Item from "./Item";

const MessageItem = ({
  active, onNavigate, onRemovePin, onTogglePin, pinned, session, dragScope, siblingCodes, onReorder,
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
  const [exporting, setExporting] = useState(false);
  const [renameOpen, setRenameOpen] = useState(false);
  const [renameTitle, setRenameTitle] = useState(session.title);
  const [renaming, setRenaming] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [moveOpen, setMoveOpen] = useState(false);
  const { sidebarAppearanceSettings } = useTheme();
  const statusStyle = sidebarAppearanceSettings.sessionStatusStyle;
  const {
    rowRef,
    running,
    unread,
    visualStatus,
    markReadNow,
  } = useSessionActivity(session, active, menuOpen || deleteOpen || moveOpen);
  const statusLabel = (() => {
    const map: Record<Exclude<SessionVisualStatus, "completed-read">, string> = {
      "waiting-approval": t("shell:chatSidebar.session.status.awaitingApproval"),
      "waiting-answer": t("shell:chatSidebar.session.status.awaitingAnswer"),
      running: t("shell:chatSidebar.session.status.running"),
      error: t("shell:chatSidebar.session.status.error"),
      "completed-unread": t("shell:chatSidebar.session.status.completedUnread"),
      "background-tasks": unread
        ? t("shell:chatSidebar.session.status.completedUnreadWithBackground")
        : t("shell:chatSidebar.session.status.backgroundTasks"),
    };
    return visualStatus === "completed-read" ? null : map[visualStatus];
  })();
  const isCyberArc = statusStyle === "cyber-arc";
  const hasSemanticSurface = isCyberArc && (
    visualStatus === "error"
    || visualStatus === "waiting-approval"
    || visualStatus === "waiting-answer"
  );
  const showRightStatusBadge = isCyberArc && (visualStatus === "waiting-approval" || visualStatus === "waiting-answer");

  // Anchor orbiting status border animations to document timeline 0 so rows that
  // enter "running" or "background-tasks" at different times rotate in lockstep.
  useLayoutEffect(() => {
    if (!isCyberArc || (visualStatus !== "running" && visualStatus !== "background-tasks")) return;
    const row = rowRef.current;
    if (!row || typeof row.getAnimations !== "function") return;
    const sync = () => {
      for (const animation of row.getAnimations({ subtree: true })) {
        if (
          "animationName" in animation
          && animation.animationName === "tron-session-border-spin"
          && animation.startTime !== 0
        ) {
          animation.startTime = 0;
        }
      }
    };
    sync();
    const frameId = requestAnimationFrame(sync);
    return () => cancelAnimationFrame(frameId);
  }, [isCyberArc, rowRef, visualStatus]);
  const [locationPending, setLocationPending] = useState(false);
  const [locationLoading, setLocationLoading] = useState(false);
  const [locationError, setLocationError] = useState("");
  const [topics, setTopics] = useState<ProjectRecord[]>([]);
  const [directories, setDirectories] = useState<DirectoryRecord[]>([]);
  const sessionParams = new URLSearchParams({ sessionCode: session.sessionCode });
  if (session.workspaceCode) sessionParams.set("workspaceCode", session.workspaceCode);
  const sessionPath = `/chats?${sessionParams}`;
  const isPackPage = session.sourceType?.toUpperCase() === "PACK_PAGE";
  const packPageLabel = isPackPage ? t("capability:source.packPage") : null;

  useEffect(() => {
    if (!moveOpen || !session.workspaceCode) return;
    let live = true;
    setLocationLoading(true); setLocationError("");
    Promise.all([fetchProjects(session.workspaceCode), listDirectories(session.workspaceCode)]).then(([projectItems, directoryItems]) => {
      if (!live) return;
      setTopics(projectItems);
      setDirectories(directoryItems);
    }).catch((reason: unknown) => { if (live) setLocationError(reason instanceof Error ? reason.message : t("shell:chatSidebar.session.locationFailed")); })
      .finally(() => { if (live) setLocationLoading(false); });
    return () => { live = false; };
  }, [moveOpen, session.workspaceCode, t]);

  async function changeLocation(target: ChatSessionMoveTarget) {
    if (!moveOpen || !session.workspaceCode || locationPending || running) return;
    setLocationPending(true);
    try {
      const updated = await moveChatSession(session.sessionCode, session.workspaceCode, target);
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", { detail: { session: updated } }));
      window.dispatchEvent(new CustomEvent("tron:topic-location-changed", { detail: { oldProjectCode: session.projectCode, projectCode: updated.projectCode } }));
      window.dispatchEvent(new Event("tron:project-created"));
      setMoveOpen(false);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.locationFailed"));
    } finally { setLocationPending(false); }
  }

  async function archive() {
    if (pendingAction) return;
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
    if (pendingAction) return;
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

  async function exportSession() {
    if (exporting) return;
    setExporting(true);
    try {
      const outcome = await exportChatSessionToMarkdown(session, {
        user: t("shell:chatSidebar.session.exportUserRole"),
        assistant: t("shell:chatSidebar.session.exportAssistantRole"),
      });
      if (outcome === "saved") {
        toast.success(t("shell:chatSidebar.session.exportSuccess"));
      } else if (outcome === "empty") {
        toast.info(t("shell:chatSidebar.session.exportEmpty"));
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("shell:chatSidebar.session.exportFailed"));
    } finally {
      setExporting(false);
    }
  }

  const contextMenuItemClassName = "gap-1.5 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4";

  const openSessionTab = () => {
    if (session.workspaceCode && useTabStore.getState().workspaceCode !== session.workspaceCode) return;
    useTabStore.getState().addTab({ title: session.title, path: sessionPath, closable: true, activeNav: `chat-session:${session.sessionCode}` });
  };

  return (
    <>
      <ContextMenu onOpenChange={setMenuOpen}>
        <ContextMenuTrigger className="block w-full text-left">
          <div ref={rowRef} className={cn("relative", isDragging && "opacity-50")} {...dropContainerProps}>
            <SidebarDropIndicator edge={dropEdge} />
            <Item
              data-theme-part="app-sidebar-session-item"
              data-session-status={visualStatus}
              data-session-status-style={statusStyle}
              data-session-unread={unread ? "true" : undefined}
              data-session-active={active ? "true" : undefined}
              disableDefaultHover={hasSemanticSurface}
              style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}
              className={cn(
                "tron-session-status-row group/session relative flex h-auto min-h-[2.75em] min-w-0 cursor-pointer items-center rounded-[var(--tron-session-status-radius,0.625rem)] py-[0.5em] pl-3",
                !hasSemanticSurface && active && "bg-sidebar-accent text-sidebar-accent-foreground",
              )}
              {...dragHandleProps}
              onClick={(event) => {
                if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
                if ((event.target as HTMLElement).closest("a, button, [data-no-drag='true']")) return;
                markReadNow();
                openSessionTab();
                onNavigate(sessionPath);
              }}
              left={
                <Link
                  to={sessionPath}
                  draggable={false}
                  title={statusLabel ? `${session.title} · ${statusLabel}` : session.title}
                  aria-label={statusLabel ? `${session.title} (${statusLabel})` : session.title}
                  className="flex min-w-0 flex-1 items-center gap-1.5"
                  onClick={(event) => {
                    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
                    markReadNow();
                    openSessionTab();
                  }}
                >
                  {pinned ? <Pin size={12} className="shrink-0 opacity-70" aria-label={t("shell:chatSidebar.session.pinned")} /> : null}
                  {!isCyberArc ? (
                    visualStatus === "waiting-approval" ? (
                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <span className="flex shrink-0 text-[var(--_st-app-border)]" role="img" aria-label={statusLabel ?? undefined}>
                              <ShieldAlert size={16} aria-hidden="true" />
                            </span>
                          }
                        />
                        <TooltipContent>{statusLabel}</TooltipContent>
                      </Tooltip>
                    ) : visualStatus === "waiting-answer" ? (
                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <span className="flex shrink-0 text-[var(--color-warning)]" role="img" aria-label={statusLabel ?? undefined}>
                              <MessageCircleQuestion size={16} aria-hidden="true" />
                            </span>
                          }
                        />
                        <TooltipContent>{statusLabel}</TooltipContent>
                      </Tooltip>
                    ) : visualStatus === "running" ? (
                      <LoaderCircle aria-label={statusLabel ?? t("common:status.running", "Running")} size={16} className="shrink-0 animate-spin" />
                    ) : visualStatus === "error" ? (
                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <span className="flex shrink-0 text-[var(--color-error)]" role="img" aria-label={statusLabel ?? undefined}>
                              <CircleAlert size={16} aria-hidden="true" />
                            </span>
                          }
                        />
                        <TooltipContent>{statusLabel}</TooltipContent>
                      </Tooltip>
                    ) : visualStatus === "background-tasks" ? (
                      <span className="flex shrink-0 items-center gap-1" aria-hidden="true">
                        {unread ? <span className="size-1.5 rounded-full bg-[var(--color-primary)]" /> : null}
                        <span className="size-1.5 animate-pulse rounded-full bg-emerald-500" />
                      </span>
                    ) : visualStatus === "completed-unread" ? (
                      <span className="size-1.5 shrink-0 rounded-full bg-[var(--color-primary)]" aria-hidden="true" />
                    ) : null
                  ) : null}
                  <span className="min-w-0 line-clamp-2 break-words leading-snug">{session.title}</span>
                  {isPackPage ? (
                    <span
                      className="inline-flex shrink-0 items-center gap-1 rounded border border-[var(--color-outline-variant)] px-1.5 py-0.5 text-[11px] leading-none text-[var(--color-on-surface-variant)]"
                      title={session.sourceCode
                        ? t("capability:source.packPageWithCode", { code: session.sourceCode })
                        : packPageLabel ?? undefined}
                    >
                      <Puzzle size={11} aria-hidden="true" />
                      <span className="max-w-[7rem] truncate">{packPageLabel}</span>
                    </span>
                  ) : null}
                </Link>
              }
              right={
                <div
                  data-no-drag="true"
                  className="relative flex h-6 shrink-0 items-center justify-end pl-1"
                >
                  {showRightStatusBadge ? (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <span
                            data-kind={visualStatus === "waiting-approval" ? "approval" : "answer"}
                            role="img"
                            aria-label={statusLabel ?? undefined}
                            className={cn(
                              "tron-session-status-badge transition-opacity",
                              "[@media(hover:hover)]:absolute [@media(hover:hover)]:right-0.5",
                              "[@media(hover:hover)]:group-hover/session:pointer-events-none [@media(hover:hover)]:group-hover/session:opacity-0",
                              "[@media(hover:hover)]:group-focus-within/session:pointer-events-none [@media(hover:hover)]:group-focus-within/session:opacity-0",
                              "[@media(hover:none)]:mr-1",
                            )}
                          >
                            {visualStatus === "waiting-approval" ? "!" : "?"}
                          </span>
                        }
                      />
                      <TooltipContent>{statusLabel}</TooltipContent>
                    </Tooltip>
                  ) : null}
                  <div
                    className={cn(
                      "pointer-events-none flex h-full shrink-0 items-center opacity-0 transition-opacity",
                      "group-hover/session:pointer-events-auto group-hover/session:opacity-100",
                      "group-focus-within/session:pointer-events-auto group-focus-within/session:opacity-100",
                      "[@media(hover:none)]:pointer-events-auto [@media(hover:none)]:opacity-100",
                      pendingAction && "pointer-events-auto opacity-100",
                    )}
                  >
                    <ActionButton
                      needHover
                      disabled={Boolean(pendingAction)}
                      className="size-6 justify-center rounded hover:bg-sidebar-accent disabled:pointer-events-none disabled:opacity-40"
                      onClick={(event) => {
                        event.preventDefault();
                        event.stopPropagation();
                        void archive();
                      }}
                      aria-label={t("common:actions.archive", "Archive")}
                    >
                      {pendingAction === "archive"
                        ? <LoaderCircle size={16} className="animate-spin" aria-hidden="true" />
                        : <Archive size={16} aria-hidden="true" />}
                    </ActionButton>
                  </div>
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
          <ContextMenuItem className={contextMenuItemClassName} disabled={running || !session.workspaceCode} onClick={() => setMoveOpen(true)}>
            <FolderInput aria-hidden="true" />{t("shell:chatSidebar.session.move")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} onClick={() => void copySessionId()}>
            <Copy aria-hidden="true" />{t("shell:chatSidebar.session.copyId")}
          </ContextMenuItem>
          <ContextMenuItem className={contextMenuItemClassName} disabled={Boolean(pendingAction)} onClick={() => void archive()}>
            <Archive aria-hidden="true" />{t("common:actions.archive", "Archive")}
          </ContextMenuItem>
          <ContextMenuItem
            className={contextMenuItemClassName}
            disabled={exporting}
            onClick={() => void exportSession()}
          >
            <Download aria-hidden="true" />{t("shell:chatSidebar.session.export")}
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem
            className={cn(contextMenuItemClassName, "text-destructive focus:bg-destructive/10 focus:text-destructive dark:focus:bg-destructive/20")}
            disabled={Boolean(pendingAction)}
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
      <Dialog open={moveOpen} onOpenChange={(open) => { if (!open && !locationPending) setMoveOpen(false); }}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader><DialogTitle>{t("shell:chatSidebar.session.move")}</DialogTitle></DialogHeader>
          <p className="text-sm text-muted-foreground">{t("shell:chatSidebar.session.moveDescription")}</p>
          {locationLoading ? <p className="text-sm text-muted-foreground">{t("shell:chatSidebar.loading")}</p> : null}
          {locationError ? <p role="alert" className="text-sm text-destructive">{locationError}</p> : null}
          {!locationLoading && !locationError ? <div className="max-h-72 space-y-3 overflow-y-auto">
            <div className="space-y-1">
              <Button variant="ghost" className="w-full justify-start" disabled={locationPending || (!session.projectCode && !session.directoryCode)} onClick={() => void changeLocation({ placement: "Quick" })}>{t("shell:chatSidebar.session.quickChats")}</Button>
            </div>
            {topics.length > 0 ? <div className="space-y-1">
              <p className="px-2 text-xs font-medium text-muted-foreground">{t("shell:chatSidebar.sections.projects")}</p>
              {topics.map((topic) => <Button key={topic.projectCode} variant="ghost" className="w-full justify-start" disabled={locationPending || session.projectCode === topic.projectCode} onClick={() => void changeLocation({ placement: "Topic", projectCode: topic.projectCode })}>{topic.name}</Button>)}
            </div> : null}
            {directories.length > 0 ? <div className="space-y-1">
              <p className="px-2 text-xs font-medium text-muted-foreground">{t("shell:chatSidebar.directories")}</p>
              {directories.map((directory) => <Button key={directory.directoryCode} variant="ghost" className="h-auto w-full justify-start py-2 text-left" disabled={locationPending || !directory.available || session.directoryCode === directory.directoryCode} onClick={() => void changeLocation({ placement: "Directory", directoryCode: directory.directoryCode })}><span className="min-w-0"><span className="block truncate">{directory.name}</span><span className="block truncate text-xs text-muted-foreground">{directory.path}</span></span></Button>)}
            </div> : null}
          </div> : null}
          <DialogFooter><Button variant="outline" disabled={locationPending} onClick={() => setMoveOpen(false)}>{t("shell:chatSidebar.project.cancel")}</Button></DialogFooter>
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
