import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import MessageItem from "./MessageItem";
import { SectionHeader } from "./SectionHeader";
import { ShowMoreButton } from "./ShowMoreButton";
import type { ChatSession } from "@/domain/chat/model";
import { sortPinnedSessions, splitPinnedSessionIds } from "../hooks/usePinnedSessionCodes";

const recentSessionListPageSize = 5;

export default function RecentSessionGroup({
  label,
  onCreate,
  canCreate,
  activeSessionCode,
  onNavigate,
  sessions,
  pinnedSessionCodes,
  onToggleSessionPin,
  onRemoveSessionPin,
  onReorderSessions,
}: {
  label?: string;
  onCreate: () => void;
  canCreate: boolean;
  activeSessionCode: string;
  onNavigate: (path: string) => void;
  sessions: ChatSession[];
  pinnedSessionCodes: string[];
  onToggleSessionPin: (sessionCode: string) => void;
  onRemoveSessionPin: (sessionCode: string) => void;
  onReorderSessions: (containerKey: string, sessionCodes: string[]) => void;
}) {
  const { t } = useTranslation("shell");
  const [open, setOpen] = useState(true);
  const [visibleSessionCount, setVisibleSessionCount] = useState(
    recentSessionListPageSize
  );
  const orderedSessions = useMemo(
    () => sortPinnedSessions(sessions, pinnedSessionCodes),
    [sessions, pinnedSessionCodes],
  );
  const { pinnedSet, pinnedIds, unpinnedIds } = useMemo(
    () => splitPinnedSessionIds(orderedSessions, pinnedSessionCodes),
    [orderedSessions, pinnedSessionCodes],
  );
  const handleSessionReorder = useCallback(
    (nextCodes: string[]) => onReorderSessions("recent", nextCodes),
    [onReorderSessions],
  );

  return (
    <section>
      <SectionHeader
        label={label ?? t("chatSidebar.recent")}
        open={open}
        onToggle={() => setOpen((value) => !value)}
        onCreate={onCreate}
        createDisabled={!canCreate}
        createLabel={t("pages:settingsShortcuts.shortcuts.newSession.label")}
        shortcutAction="newSession"
      />
      {open ? (
        <div className="flex flex-col gap-1">
          {orderedSessions.slice(0, visibleSessionCount).map((session) => {
            const sessionPinned = pinnedSet.has(session.sessionCode);
            return (
              <MessageItem
                key={session.sessionCode}
                active={activeSessionCode === session.sessionCode}
                onNavigate={onNavigate}
                session={session}
                pinned={sessionPinned}
                dragScope={`session:recent:${sessionPinned ? "pinned" : "unpinned"}`}
                siblingCodes={sessionPinned ? pinnedIds : unpinnedIds}
                onReorder={handleSessionReorder}
                onTogglePin={() => onToggleSessionPin(session.sessionCode)}
                onRemovePin={() => onRemoveSessionPin(session.sessionCode)}
              />
            );
          })}
          {sessions.length > visibleSessionCount ? (
            <ShowMoreButton
              className="ml-2"
              onClick={() =>
                setVisibleSessionCount(
                  (count) => count + recentSessionListPageSize
                )
              }
            />
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
