import { Folder, FolderOpen } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/shared/lib/utils";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { ChatSession } from "@/domain/chat/model";
import type { ProjectRecord } from "@/domain/project";
import { sortPinnedSessions, splitPinnedSessionIds } from "../hooks/usePinnedSessionCodes";
import { SidebarDropIndicator, useSidebarSortableItem } from "../hooks/useSidebarDragSort";
import { useSidebarExpandState } from "../hooks/useSidebarExpandState";

import MessageItem from "./MessageItem";
import ActionsMenu from "./ActionsMenu";
import CreateByProject from "./CreateByProject";
import ActionButton from "./ActionButton";
import Item from "./Item";
import { ShowMoreButton } from "./ShowMoreButton";

const sessionListPageSize = 5;

const SessionGroup = ({
  project,
  activeSessionCode,
  onNavigate,
  sessions,
  selected,
  pinned,
  pinnedSessionCodes,
  dragScope,
  siblingProjectCodes,
  onReorderProjects,
  onReorderSessions,
  onEdit,
  onRefresh,
  onToggleSessionPin,
  onRemoveSessionPin,
  onSelect,
  toggleAllState,
}: {
  project: ProjectRecord;
  activeSessionCode: string;
  onNavigate: (path: string) => void;
  sessions: ChatSession[];
  selected: boolean;
  pinned: boolean;
  pinnedSessionCodes: string[];
  dragScope: string;
  siblingProjectCodes: string[];
  onReorderProjects: (projectCodes: string[]) => void;
  onReorderSessions: (containerKey: string, sessionCodes: string[]) => void;
  onEdit: () => void;
  onRefresh: () => void;
  onToggleSessionPin: (sessionCode: string) => void;
  onRemoveSessionPin: (sessionCode: string) => void;
  onSelect: (projectCode: string) => void;
  toggleAllState?: { open: boolean; version: number };
}) => {
  const { t } = useTranslation("shell");
  const [open, setOpen] = useSidebarExpandState(
    `project:${project.projectCode}:open`,
    toggleAllState ? toggleAllState.open : true,
  );
  useEffect(() => {
    if (toggleAllState && toggleAllState.version > 0) {
      setOpen(toggleAllState.open);
    }
  }, [toggleAllState?.open, toggleAllState?.version, setOpen]);
  const [visibleSessionCount, setVisibleSessionCount] =
    useState(sessionListPageSize);
  const TopicIcon = open ? FolderOpen : Folder;
  const { isDragging, dropEdge, dragHandleProps, dropContainerProps } = useSidebarSortableItem({
    scope: dragScope,
    id: project.projectCode,
    siblingIds: siblingProjectCodes,
    onReorder: onReorderProjects,
  });
  const orderedSessions = useMemo(
    () => sortPinnedSessions(sessions, pinnedSessionCodes),
    [sessions, pinnedSessionCodes],
  );
  const { pinnedSet, pinnedIds, unpinnedIds } = useMemo(
    () => splitPinnedSessionIds(orderedSessions, pinnedSessionCodes),
    [orderedSessions, pinnedSessionCodes],
  );
  const containerKey = `project:${project.projectCode}`;
  const handleSessionReorder = useCallback(
    (nextCodes: string[]) => onReorderSessions(containerKey, nextCodes),
    [containerKey, onReorderSessions],
  );
  return (
    <section
      className={cn("relative", isDragging && "opacity-50")}
      {...dropContainerProps}
    >
      <SidebarDropIndicator edge={dropEdge} />
      <Item
        style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}
        className={cn(
          "group/project flex h-auto min-h-[2em] py-[0.25em] pl-2 w-full min-w-0 items-center gap-1",
        )}
        {...dragHandleProps}
        left={
          <ActionButton
            aria-expanded={open}
            className="flex min-w-0 flex-1 items-center gap-2 text-left justify-start truncate text-muted-foreground group-hover/project:text-foreground transition-colors"
            onClick={() => {
              setOpen((value) => !value);
              onSelect(project.projectCode);
              onNavigate(`/topics/${encodeURIComponent(project.projectCode)}`);
            }}
          >
            <TopicIcon size={16} className="shrink-0" aria-hidden="true" />
            <span className="truncate" title={project.name} style={{ fontSize: "var(--tron-session-title-size, 1rem)" }}>{project.name}</span>
          </ActionButton>
        }
        right={
          <div data-no-drag="true" className="flex shrink-0 gap-2 items-center opacity-0 pointer-events-none group-hover/project:opacity-100 group-hover/project:pointer-events-auto group-focus-within/project:opacity-100 group-focus-within/project:pointer-events-auto [@media(hover:none)]:opacity-100 [@media(hover:none)]:pointer-events-auto has-[button[data-popup-open]]:opacity-100 has-[button[data-popup-open]]:pointer-events-auto">
            <CreateByProject project={project} sessions={sessions} />
            <ActionsMenu
              project={project}
              onEdit={onEdit}
              onRefresh={onRefresh}
            />
          </div>
        }
      />
      {open ? (
        <div className="flex flex-col gap-1 pl-1.5">
          {orderedSessions.slice(0, visibleSessionCount).map((session) => {
            const sessionPinned = pinnedSet.has(session.sessionCode);
            return (
              <MessageItem
                key={session.sessionCode}
                active={activeSessionCode === session.sessionCode}
                onNavigate={onNavigate}
                session={session}
                pinned={sessionPinned}
                dragScope={`session:${containerKey}:${sessionPinned ? "pinned" : "unpinned"}`}
                siblingCodes={sessionPinned ? pinnedIds : unpinnedIds}
                onReorder={handleSessionReorder}
                onTogglePin={() => onToggleSessionPin(session.sessionCode)}
                onRemovePin={() => onRemoveSessionPin(session.sessionCode)}
              />
            );
          })}
          {sessions.length === 0 ? (
            <p className="py-1 pl-6 text-sm opacity-45">{t("shell:chatSidebar.noSessions")}</p>
          ) : null}
          {sessions.length > visibleSessionCount ? (
            <ShowMoreButton
              className="ml-2"
              onClick={() =>
                setVisibleSessionCount((count) => count + sessionListPageSize)
              }
            />
          ) : null}
        </div>
      ) : null}
    </section>
  );
};

export default SessionGroup;
