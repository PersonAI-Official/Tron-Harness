import { ChevronDown, Folder, FolderX, Plus } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup,
  DropdownMenuRadioItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useToast } from "@/components/ui/toast";
import { setChatWorkingDirectory } from "@/domain/chat/api/sessionLocationApi";
import type { ChatSession } from "@/domain/chat/model";
import { useDirectories } from "@/domain/directory/hooks/useDirectories";
import { useSystemDirectoryPicker } from "@/domain/directory/hooks/useSystemDirectoryPicker";
import { getTopicMemo, type TopicReference } from "@/domain/project/api/topicApi";

interface SelectableDirectory {
  directoryCode: string;
  name: string;
  path: string;
  available: boolean;
}

export function ChatWorkingDirectoryControl({ session, workspaceCode, draftProjectCode, draftDirectoryCode, draftSelection, onDraftSelection, disabled }: {
  session?: ChatSession | null;
  workspaceCode: string;
  draftProjectCode?: string;
  draftDirectoryCode?: string;
  draftSelection: string | null | undefined;
  onDraftSelection: (value: string | null) => void;
  disabled: boolean;
}) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const { items: workspaceDirectories, loading: directoriesLoading, error: directoriesError, refresh: refreshDirectories } = useDirectories(workspaceCode);
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [topicReferences, setTopicReferences] = useState<TopicReference[]>([]);
  const [topicLoading, setTopicLoading] = useState(false);
  const [topicError, setTopicError] = useState<string | null>(null);
  const [topicRefreshKey, setTopicRefreshKey] = useState(0);

  const topicProjectCode = session ? (session.projectCode ?? null) : (draftProjectCode ?? null);
  const refreshTopic = useCallback(() => setTopicRefreshKey((value) => value + 1), []);

  useEffect(() => {
    if (!topicProjectCode) {
      setTopicReferences([]);
      setTopicLoading(false);
      setTopicError(null);
      return;
    }
    const controller = new AbortController();
    setTopicLoading(true);
    setTopicError(null);
    getTopicMemo(topicProjectCode, controller.signal)
      .then((memo) => {
        if (!controller.signal.aborted) {
          setTopicReferences(memo.references.filter((ref) => ref.kind === "Directory"));
        }
      })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) {
          setTopicError(reason instanceof Error ? reason.message : t("chatSidebar.directory.loadFailed"));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setTopicLoading(false);
      });
    return () => controller.abort();
  }, [topicProjectCode, topicRefreshKey, t]);

  const items: SelectableDirectory[] = useMemo(() => {
    if (!topicProjectCode) {
      return workspaceDirectories.map((directory) => ({
        directoryCode: directory.directoryCode,
        name: directory.name,
        path: directory.path,
        available: directory.available,
      }));
    }
    const byCode = new Map(workspaceDirectories.map((directory) => [directory.directoryCode, directory]));
    return topicReferences.map((reference) => {
      const matched = byCode.get(reference.targetCode);
      return {
        directoryCode: reference.targetCode,
        name: matched?.name ?? reference.label,
        path: matched?.path ?? reference.directoryPath ?? "",
        available: matched ? matched.available : reference.available,
      };
    });
  }, [topicProjectCode, topicReferences, workspaceDirectories]);

  const loading = topicProjectCode ? topicLoading : directoriesLoading;
  const error = topicProjectCode ? topicError : directoriesError;
  const refresh = topicProjectCode ? refreshTopic : refreshDirectories;

  const currentCode = session
    ? (session.directoryCode ?? session.workingDirectoryCode ?? null)
    : (draftSelection !== undefined ? draftSelection : (draftDirectoryCode ?? null));
  const current = items.find((item) => item.directoryCode === currentCode)
    ?? workspaceDirectories.find((item) => item.directoryCode === currentCode);

  async function select(code: string | null) {
    if (disabled || pending) return;
    if (code === currentCode) { setOpen(false); return; }
    if (!session) { onDraftSelection(code); setOpen(false); return; }
    setPending(true);
    try {
      const updated = await setChatWorkingDirectory(session.sessionCode, workspaceCode, code);
      window.dispatchEvent(new CustomEvent("tron:chat-session-updated", { detail: { session: updated } }));
      window.dispatchEvent(new CustomEvent("tron:topic-location-changed", { detail: { oldProjectCode: session.projectCode, projectCode: updated.projectCode } }));
      window.dispatchEvent(new Event("tron:project-created"));
      setOpen(false);
    } catch (reason) { toast.error(reason instanceof Error ? reason.message : t("chatSidebar.session.locationFailed")); }
    finally { setPending(false); }
  }

  const picker = useSystemDirectoryPicker(workspaceCode, (directory) => select(directory.directoryCode));
  const busy = pending || picker.saving;

  return <DropdownMenu open={open} onOpenChange={(value) => {
    if (value) refresh();
    setOpen(value);
  }}>
    <DropdownMenuTrigger render={<Button type="button" size="sm" variant="ghost"
      className="h-8 min-w-0 gap-2 rounded-md px-2 text-xs text-muted-foreground hover:text-foreground data-popup-open:bg-accent data-popup-open:text-foreground"
      disabled={disabled || busy || !workspaceCode} title={current?.path ?? undefined}
      aria-label={t("chatSidebar.session.workingDirectory")} />}>
      <Folder size={14} className="shrink-0" aria-hidden="true" />
      <span className="max-w-48 truncate">{current?.name ?? (currentCode ? t("chatSidebar.directory.unavailable") : t("chatSidebar.session.noDirectory"))}</span>
      <ChevronDown size={13} className="shrink-0" aria-hidden="true" />
    </DropdownMenuTrigger>
    <DropdownMenuContent align="start" side="top" sideOffset={6}
      className="w-64 max-w-[calc(100vw-2rem)] p-1.5" aria-label={t("chatSidebar.session.workingDirectory")}>
      {loading && !items.length ? <div role="status" className="px-2 py-2 text-xs text-muted-foreground">{t("chatSidebar.loading")}</div> : null}
      {error ? <DropdownMenuItem closeOnClick={false} className="min-h-9 px-2 text-destructive" onClick={refresh}>{t("chatSidebar.directory.loadFailed")}</DropdownMenuItem> : null}
      <DropdownMenuRadioGroup value={currentCode ?? ""} onValueChange={(value) => void select(value || null)} className="max-h-72 overflow-y-auto">
        {items.map((directory) => <Tooltip key={directory.directoryCode}>
          <TooltipTrigger render={<DropdownMenuRadioItem value={directory.directoryCode} label={directory.name}
            closeOnClick disabled={busy || !directory.available} className="min-h-9 gap-2 px-2 pr-8 text-xs" />}>
            <Folder size={14} className="text-muted-foreground" aria-hidden="true" />
            <span className="min-w-0 flex-1 truncate">{directory.name}</span>
            {!directory.available && <span className="text-xs text-muted-foreground">{t("chatSidebar.directory.unavailable")}</span>}
          </TooltipTrigger>
          <TooltipContent side="right" sideOffset={10} className="max-w-sm break-all">{directory.path}</TooltipContent>
        </Tooltip>)}
        <DropdownMenuRadioItem value="" closeOnClick disabled={busy} className="min-h-9 gap-2 px-2 pr-8 text-xs">
          <FolderX size={14} className="text-muted-foreground" aria-hidden="true" />
          <span className="truncate">{t("chatSidebar.session.noDirectory")}</span>
        </DropdownMenuRadioItem>
      </DropdownMenuRadioGroup>
      {!topicProjectCode ? <>
        <DropdownMenuSeparator className="mx-0 my-1" />
        <DropdownMenuItem disabled={busy || disabled} className="min-h-9 gap-2 px-2 text-xs" onClick={() => { setOpen(false); void picker.choose(); }}>
          <Plus size={14} className="text-muted-foreground" aria-hidden="true" />
          {t("chatSidebar.directory.add")}…
        </DropdownMenuItem>
      </> : null}
    </DropdownMenuContent>
  </DropdownMenu>;
}
