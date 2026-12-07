import { MoreHorizontal } from "lucide-react";
import { useState } from "react";

import { useTranslation } from "react-i18next";
import { notifyArchivedChatSessions } from "@/domain/chat/hooks/useChatSessionGroupList";
import { archiveProject, archiveProjectSessions, deleteProject, type ProjectRecord } from "@/domain/project";
import { ConfirmDialog } from "@/components/confirm-dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useToast } from "@/components/ui/toast";
import ActionButton from "./ActionButton";

const ActionsMenu = ({
  onEdit,
  onRefresh,
  project,
}: {
  onEdit: () => void;
  onRefresh: () => void;
  project: ProjectRecord;
}) => {
  const toast = useToast();
  const { t } = useTranslation("shell");
  const [archiveSessionsOpen, setArchiveSessionsOpen] = useState(false);
  const [archiveChatsOpen, setArchiveChatsOpen] = useState(false);
  const [removalOpen, setRemovalOpen] = useState(false);
  const [pending, setPending] = useState(false);

  async function mutate(action: "archiveSessions" | "archive" | "delete") {
    if (pending) return;
    setPending(true);
    try {
      const result = await (
        action === "delete"
          ? deleteProject(project.projectCode)
          : action === "archive"
            ? archiveProject(project.projectCode)
            : archiveProjectSessions(project.projectCode)
      );
      notifyArchivedChatSessions(
        result.sessionCodes,
        action === "archiveSessions" ? undefined : { projectCodes: [project.projectCode] },
      );
      window.dispatchEvent(new Event("tron:project-created"));
      onRefresh();
      setArchiveSessionsOpen(false);
      setArchiveChatsOpen(false);
      setRemovalOpen(false);
      const successKey = action === "delete"
        ? "chatSidebar.project.removed"
        : action === "archive"
          ? "chatSidebar.project.archived"
          : "chatSidebar.project.archiveSessionsSuccess";
      toast.success(t(successKey));
    } catch (error) {
      const fallbackKey = action === "delete"
        ? "chatSidebar.project.removeFailed"
        : action === "archive"
          ? "chatSidebar.project.archiveFailed"
          : "chatSidebar.project.archiveSessionsFailed";
      toast.error(error instanceof Error ? error.message : t(fallbackKey));
    } finally { setPending(false); }
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <ActionButton
              needHover
              onClick={(event) => event.stopPropagation()}
              aria-label={t("common:actions.more", "More")}
            ><MoreHorizontal size={16} aria-hidden="true" /></ActionButton>
          }
        />
        <DropdownMenuContent
          className="duration-10"
          align="start"
          onClick={(event) => event.stopPropagation()}
        >
          <DropdownMenuItem onClick={onEdit}>{t("shell:chatSidebar.project.edit")}</DropdownMenuItem>
          <DropdownMenuItem
            disabled={pending}
            onClick={() => setArchiveSessionsOpen(true)}
          >
            {t("shell:chatSidebar.project.archiveSessions")}
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={pending}
            onClick={() => setArchiveChatsOpen(true)}
          >
            {t("shell:chatSidebar.project.archiveChats")}
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem
            variant="destructive"
            disabled={pending}
            onClick={() => setRemovalOpen(true)}
          >
            {t("shell:chatSidebar.project.removeProject")}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <ConfirmDialog
        cancelText={t("shell:chatSidebar.project.cancel")}
        confirmText={t("shell:chatSidebar.project.archiveSessions")}
        description={t("shell:chatSidebar.project.archiveSessionsDescription", {
          name: project.name,
        })}
        open={archiveSessionsOpen}
        pending={pending}
        title={t("shell:chatSidebar.project.archiveSessionsTitle")}
        tone="default"
        onCancel={() => setArchiveSessionsOpen(false)}
        onConfirm={() => void mutate("archiveSessions")}
      />
      <ConfirmDialog
        cancelText={t("shell:chatSidebar.project.cancel")}
        confirmText={t("shell:chatSidebar.project.archiveChats")}
        description={t("shell:chatSidebar.confirmations.archiveDescription", {
          name: project.name,
        })}
        open={archiveChatsOpen}
        pending={pending}
        title={t("shell:chatSidebar.confirmations.archiveTitle")}
        tone="default"
        onCancel={() => setArchiveChatsOpen(false)}
        onConfirm={() => void mutate("archive")}
      />
      <ConfirmDialog
        cancelText={t("shell:chatSidebar.project.cancel")}
        confirmText={t("shell:chatSidebar.project.removeProject")}
        description={t("shell:chatSidebar.confirmations.removeDescription", {
          name: project.name,
        })}
        open={removalOpen}
        pending={pending}
        title={t("shell:chatSidebar.confirmations.removeTitle")}
        onCancel={() => setRemovalOpen(false)}
        onConfirm={() => void mutate("delete")}
      />
    </>
  );
};

export default ActionsMenu;
