import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Plus, Trash2 } from "lucide-react";
import { Link } from "react-router";

import { Button } from "@/components/ui/button";
import { InfoTooltip } from "@/components/info-tooltip/InfoTooltip";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useToast } from "@/components/ui/toast";
import { useDirectories } from "@/domain/directory/hooks/useDirectories";
import { createResource } from "@/domain/resource/api";
import { suggestQuickResourceType } from "@/domain/resource/features/quick-upload/quickResourceUpload";
import { fetchTaskPage } from "@/domain/task/api/taskApi";
import type { TaskListItem } from "@/domain/task/model";
import { addTopicReference, type AddTopicReference, type TopicMemo, type TopicReferenceKind } from "../api/topicApi";
import { listConnections, searchRepositories, type ConnectorRecord, type ConnectorRepository } from "../api/connectorApi";

import { TopicFileResourcePicker } from "./TopicFileResourcePicker";

type Mode = TopicReferenceKind;

type LinkDraft = {
  id: string;
  url: string;
  label: string;
  invalid: boolean;
};

function createLinkDraft(url = "", label = ""): LinkDraft {
  return { id: crypto.randomUUID(), url, label, invalid: false };
}

function normalizeTopicLink(value: string): string | null {
  const address = value.trim();
  if (!address || /[\s\\]/u.test(address) || /^\/(?!\/)|^\.\.?\//.test(address)) return null;
  // Only infer HTTPS for a host, never reinterpret an explicit non-web scheme.
  const hasScheme = /^[a-z][a-z\d+.-]*:/i.test(address);
  const candidate = address.startsWith("//") ? `https:${address}` : hasScheme ? address : `https://${address}`;
  try {
    const url = new URL(candidate);
    if (!["http:", "https:"].includes(url.protocol) || !url.hostname || url.username || url.password
      || new TextEncoder().encode(url.href).length > 8192) return null;
    return url.href;
  } catch {
    return null;
  }
}

export function TopicReferencePicker({ open, onOpenChange, projectCode, workspaceCode, revision, onAdded }: {
  open: boolean; onOpenChange: (open: boolean) => void; projectCode: string; workspaceCode: string;
  revision: number; onAdded: (memo: TopicMemo) => void;
}) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const { items: directories, refresh: refreshDirectories } = useDirectories(workspaceCode);
  const [mode, setMode] = useState<Mode>("Directory");
  const [query, setQuery] = useState("");
  const [tasks, setTasks] = useState<TaskListItem[]>([]);
  const [connections, setConnections] = useState<ConnectorRecord[]>([]);
  const [connectionCode, setConnectionCode] = useState("");
  const [repositories, setRepositories] = useState<ConnectorRepository[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [linkRows, setLinkRows] = useState<LinkDraft[]>(() => [createLinkDraft()]);
  const [pending, setPending] = useState(false);
  useEffect(() => {
    if (!open) return;
    setLinkRows([createLinkDraft()]);
    refreshDirectories();
    let live = true;
    listConnections().then((values) => {
      if (!live) return;
      setConnections(values);
      setConnectionCode((current) => values.some((item) => item.connectionCode === current) ? current : values[0]?.connectionCode ?? "");
    }).catch((reason: unknown) => { if (live) toast.error(reason instanceof Error ? reason.message : t("topic.loadFailed")); });
    return () => { live = false; };
  }, [open, workspaceCode, t, toast, refreshDirectories]);

  async function add(input: Omit<AddTopicReference, "revision">) {
    if (pending) return;
    setPending(true);
    try { onAdded(await addTopicReference(projectCode, { ...input, revision })); onOpenChange(false); }
    catch (reason) { toast.error(reason instanceof Error ? reason.message : t("topic.saveFailed")); }
    finally { setPending(false); }
  }

  function updateLinkRow(id: string, patch: Partial<LinkDraft>) {
    setLinkRows((rows) => rows.map((row) => (row.id === id ? { ...row, ...patch } : row)));
  }

  function removeLinkRow(id: string) {
    setLinkRows((rows) => (rows.length > 1 ? rows.filter((row) => row.id !== id) : [createLinkDraft()]));
  }

  function handleLinkPaste(id: string, event: React.ClipboardEvent<HTMLInputElement>) {
    const pasted = event.clipboardData.getData("text");
    if (!/[\r\n]/.test(pasted)) return;
    const lines = pasted
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    if (lines.length <= 1) return;
    event.preventDefault();
    setLinkRows((rows) => {
      const index = rows.findIndex((row) => row.id === id);
      if (index < 0) return rows;
      const current = rows[index];
      const replacement = lines.map((line, offset) =>
        createLinkDraft(line, offset === 0 ? current.label : ""),
      );
      return [...rows.slice(0, index), ...replacement, ...rows.slice(index + 1)];
    });
  }

  async function addLinks() {
    if (pending) return;
    const active = linkRows.filter((row) => row.url.trim() || row.label.trim());
    if (!active.length) return;

    const prepared: Array<{ id: string; url: string; label: string }> = [];
    const invalidIds = new Set<string>();
    const seenUrls = new Set<string>();
    for (const row of active) {
      const url = normalizeTopicLink(row.url);
      if (!url) {
        invalidIds.add(row.id);
        continue;
      }
      if (seenUrls.has(url)) continue;
      seenUrls.add(url);
      const fallbackLabel = [...url].length <= 200 ? url : new URL(url).hostname.slice(0, 200);
      prepared.push({ id: row.id, url, label: row.label.trim() || fallbackLabel });
    }

    if (invalidIds.size > 0) {
      setLinkRows((rows) => rows.map((row) => ({ ...row, invalid: invalidIds.has(row.id) })));
      toast.error(t("topic.invalidLink"));
      return;
    }
    if (!prepared.length) return;

    setPending(true);
    let currentRevision = revision;
    const completedIds = new Set<string>();
    try {
      for (const item of prepared) {
        const memo = await addTopicReference(projectCode, {
          revision: currentRevision,
          kind: "Link",
          targetCode: item.url,
          connectionCode: null,
          label: item.label,
          url: item.url,
        });
        currentRevision = memo.revision;
        completedIds.add(item.id);
        onAdded(memo);
      }
      setLinkRows([createLinkDraft()]);
      onOpenChange(false);
    } catch (reason) {
      if (completedIds.size > 0) {
        setLinkRows((rows) => {
          const remaining = rows.filter((row) => !completedIds.has(row.id));
          return remaining.length ? remaining : [createLinkDraft()];
        });
      }
      toast.error(reason instanceof Error ? reason.message : t("topic.saveFailed"));
    } finally {
      setPending(false);
    }
  }

  async function search() {
    if (pending) return;
    setPending(true);
    try {
      if (mode === "Task") {
        const result = await fetchTaskPage({ workspaceCode, search: query.trim() || undefined, current: 1, size: 50 });
        setTasks(result.records);
      } else if (mode === "Repository" && connectionCode) {
        const result = await searchRepositories(connectionCode, query);
        setRepositories(result.records); setNextCursor(result.nextCursor);
      }
    } catch (reason) { toast.error(reason instanceof Error ? reason.message : t("topic.loadFailed")); }
    finally { setPending(false); }
  }

  async function moreRepositories() {
    if (!nextCursor || !connectionCode || pending) return;
    setPending(true);
    try {
      const result = await searchRepositories(connectionCode, query, nextCursor);
      setRepositories((current) => [...current, ...result.records]); setNextCursor(result.nextCursor);
    } catch (reason) { toast.error(reason instanceof Error ? reason.message : t("topic.loadFailed")); }
    finally { setPending(false); }
  }

  async function upload(file: File) {
    if (pending) return;
    setPending(true);
    try {
      const result = await createResource({
        workspaceCode,
        resourceCode: `topic-${crypto.randomUUID()}`,
        kind: suggestQuickResourceType(file.name),
        name: file.name,
        description: "",
        allowInheritance: false,
        projectCode,
        file,
      });
      const memo = await addTopicReference(projectCode, { revision, kind: "Resource", targetCode: result.resourceCode, connectionCode: null, label: file.name, url: null });
      onAdded(memo); onOpenChange(false);
    } catch (reason) { toast.error(reason instanceof Error ? reason.message : t("topic.uploadFailed")); }
    finally { setPending(false); }
  }

  function selectMode(value: Mode) { setMode(value); setQuery(""); setRepositories([]); setNextCursor(null); setTasks([]); }

  return <Dialog open={open} onOpenChange={(value) => { if (!pending) onOpenChange(value); }}><DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
    <DialogHeader><DialogTitle>{t("topic.addReference")}</DialogTitle></DialogHeader>
    <div className="flex flex-wrap gap-1">{(["Directory", "Repository", "Resource", "Task", "Link"] as Mode[]).map((value) => <Button key={value} size="sm" disabled={pending} variant={mode === value ? "secondary" : "ghost"} onClick={() => selectMode(value)}>{t(`topic.kind.${value}`)}</Button>)}</div>
    {mode === "Directory" ? <div className="space-y-1">{directories.length ? directories.map((directory) => <Button key={directory.directoryCode} variant="ghost" className="h-auto w-full justify-start py-2 text-left" disabled={pending} onClick={() => void add({ kind: "Directory", targetCode: directory.directoryCode, connectionCode: null, label: directory.name, url: null })}><span className="min-w-0"><span className="block truncate">{directory.name}</span><span className="block truncate text-xs text-muted-foreground">{directory.path}</span></span></Button>) : <p className="text-sm text-muted-foreground">{t("topic.noDirectories")}</p>}</div> : null}
    {mode === "Link" ? <div className="space-y-4">
      <div className="space-y-3">
        {linkRows.map((row, index) => (
          <div key={row.id} className="space-y-2 rounded-lg border border-border p-3">
            <div className="flex items-start gap-2">
              <Field className="min-w-0 flex-1">
                <div className="flex items-center gap-0.5">
                  <FieldLabel htmlFor={`topic-link-${row.id}`}>{t("topic.url")}</FieldLabel>
                  {index === 0 ? (
                    <InfoTooltip variant="icon" ariaLabel={t("topic.url")}>
                      {t("topic.linkMultiHint")}
                    </InfoTooltip>
                  ) : null}
                </div>
                <Input
                  id={`topic-link-${row.id}`}
                  value={row.url}
                  aria-invalid={row.invalid || undefined}
                  disabled={pending}
                  onPaste={(event) => handleLinkPaste(row.id, event)}
                  onChange={(event) => updateLinkRow(row.id, { url: event.target.value, invalid: false })}
                  placeholder="https://example.com"
                />
              </Field>
              {linkRows.length > 1 ? (
                <Button
                  type="button"
                  size="icon-sm"
                  variant="ghost"
                  className={index === 0 ? "mt-7 shrink-0 text-muted-foreground hover:text-destructive" : "mt-6 shrink-0 text-muted-foreground hover:text-destructive"}
                  disabled={pending}
                  aria-label={t("topic.removeLinkRow")}
                  onClick={() => removeLinkRow(row.id)}
                >
                  <Trash2 size={14} />
                </Button>
              ) : null}
            </div>
            <Field>
              <FieldLabel htmlFor={`topic-link-label-${row.id}`}>{t("topic.label")}</FieldLabel>
              <Input
                id={`topic-link-label-${row.id}`}
                value={row.label}
                maxLength={200}
                disabled={pending}
                onChange={(event) => updateLinkRow(row.id, { label: event.target.value })}
              />
            </Field>
          </div>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          variant="outline"
          disabled={pending}
          onClick={() => setLinkRows((rows) => [...rows, createLinkDraft()])}
        >
          <Plus size={14} />
          {t("topic.addMoreLinks")}
        </Button>
        <Button
          data-dialog-primary
          disabled={pending || !linkRows.some((row) => row.url.trim())}
          onClick={() => void addLinks()}
        >
          {(() => {
            const count = linkRows.filter((row) => row.url.trim()).length;
            return count > 1 ? t("topic.addCount", { count }) : t("topic.add");
          })()}
        </Button>
      </div>
    </div> : null}
    {mode === "Repository" ? <div className="space-y-3">
      <div className="flex flex-wrap gap-1">{connections.map((connection) => <Button key={connection.connectionCode} variant={connectionCode === connection.connectionCode ? "secondary" : "ghost"} size="sm" onClick={() => { setConnectionCode(connection.connectionCode); setRepositories([]); setNextCursor(null); }}>{connection.name}</Button>)}</div>
      <Link className="text-sm text-primary underline" to="/settings/code-repositories" onClick={() => onOpenChange(false)}>{t("topic.manageConnections")}</Link>
    </div> : null}
    {mode === "Resource" && open ? <TopicFileResourcePicker key={workspaceCode} workspaceCode={workspaceCode} pending={pending}
      onSelect={(resource) => void add({ kind: "Resource", targetCode: resource.resourceCode, connectionCode: null, label: resource.name, url: null })}
      onUpload={upload} /> : null}
    {mode === "Task" || mode === "Repository" ? <div className="flex gap-2"><Input aria-label={t("topic.search")} value={query} onChange={(event) => setQuery(event.target.value)} placeholder={t("topic.searchPlaceholder")} /><Button data-dialog-primary disabled={pending || (mode === "Repository" && !connectionCode)} onClick={() => void search()}>{t("topic.search")}</Button></div> : null}
    {mode === "Task" ? <div className="space-y-1">{tasks.map((task) => <Button key={task.taskCode} variant="ghost" className="w-full justify-start" onClick={() => void add({ kind: "Task", targetCode: task.taskCode, connectionCode: null, label: task.title, url: null })}>{task.title}</Button>)}</div> : null}
    {mode === "Repository" ? <div className="space-y-1">{repositories.map((repository) => <Button key={repository.id} variant="ghost" className="w-full justify-start" onClick={() => void add({ kind: "Repository", targetCode: repository.id, connectionCode, label: repository.fullName, url: repository.webUrl })}>{repository.fullName}</Button>)}{nextCursor ? <Button variant="ghost" onClick={() => void moreRepositories()} disabled={pending}>{t("topic.more")}</Button> : null}</div> : null}
    <DialogFooter><Button variant="outline" disabled={pending} onClick={() => onOpenChange(false)}>{t("topic.close")}</Button></DialogFooter>
  </DialogContent></Dialog>;
}
