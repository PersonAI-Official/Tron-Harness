import { Trash2, Users } from "lucide-react";
import { SkillAgentGrants } from "../components/SkillAgentGrants";
import { useEffect, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { SkillCandidatesPanel } from "../components/SkillCandidatesPanel";
import { Badge } from "@/components/ui/badge";
import { DataTable } from "@/components/data-table";
import { SearchField } from "@/components/search-field";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog";
import { TablePagination } from "@/components/table-pagination";
import { useTablePagination } from "@/shared/hooks/useTablePagination";
import { SurfaceCard } from "@/shared";
import { cn } from "@/shared/lib/utils";
import { useToast } from "@/components/ui/toast";
import {
  fetchRegistrySkills,
  uninstallRegistrySkill,
  updateRegistrySkills,
  CAPABILITY_RESOURCES_CHANGED,
  notifyCapabilityResourcesChanged,
} from "@/domain/skill/api";
import type {
  RegistrySkillRecord,
} from "@/domain/skill/model";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export function InstalledSkillsPage() {
  const { t } = useTranslation("pages");
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") === "approvals" || params.has("candidateCode") ? "approvals" : "installed";
  return (
    <Tabs value={tab} onValueChange={(value) => setParams((previous) => {
      const next = new URLSearchParams(previous);
      if (value === "approvals") next.set("tab", "approvals");
      else { next.delete("tab"); next.delete("candidateCode"); }
      return next;
    })}>
      <TabsList variant="line">
        <TabsTrigger value="installed">{t("skillCandidates.installedTab")}</TabsTrigger>
        <TabsTrigger value="approvals">{t("skillCandidates.approvalsTab")}</TabsTrigger>
      </TabsList>
      <TabsContent value="installed"><InstalledSkillList /></TabsContent>
      <TabsContent value="approvals"><SkillCandidatesPanel /></TabsContent>
    </Tabs>
  );
}

function getSkillSourceLabel(skill: Pick<RegistrySkillRecord, "providerPackId" | "providerPackName" | "sourceType">) {
  return skill.providerPackId
    ? skill.providerPackName?.trim() || skill.providerPackId
    : skill.sourceType;
}

function getSkillSourceRefLabel(skill: Pick<RegistrySkillRecord, "providerPackId" | "providerPackName" | "sourceRef">) {
  if (skill.providerPackId && skill.sourceRef === skill.providerPackId) {
    return skill.providerPackName?.trim() || skill.providerPackId;
  }
  return skill.sourceRef;
}

function InstalledSkillList() {
  const { t, i18n } = useTranslation("pages");
  const navigate = useNavigate();
  const toast = useToast();
  const [skills, setSkills] = useState<RegistrySkillRecord[]>([]);
  const [search, setSearch] = useState("");
  const [sourceFilter, setSourceFilter] = useState("all");
  const [assignmentFilter, setAssignmentFilter] = useState<"all" | "unassigned">("all");
  const [grant, setGrant] = useState<RegistrySkillRecord | null>(null);
  const [uninstall, setUninstall] = useState<RegistrySkillRecord | null>(null);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const sourceOptions = Array.from(
    skills.reduce((map, s) => {
      const value = s.providerPackId || s.sourceType;
      if (!value) return map;
      if (!map.has(value)) {
        map.set(value, getSkillSourceLabel(s));
      }
      return map;
    }, new Map<string, string>())
  )
    .map(([value, label]) => ({ value, label }))
    .sort((a, b) => a.label.localeCompare(b.label));
  const selectedSourceLabel =
    sourceFilter === "all"
      ? t("installedSkills.filters.allSources")
      : sourceOptions.find((option) => option.value === sourceFilter)?.label ??
        sourceFilter;
  const pagination = useTablePagination(
    skills.filter((s) => {
      const source = s.providerPackId || s.sourceType;
      const matchesSource = sourceFilter === "all" || source === sourceFilter;
      const matchesSearch = `${s.skillName} ${s.description ?? ""} ${s.sourceRef} ${s.providerPackName ?? ""}`
        .toLowerCase()
        .includes(search.toLowerCase());
      const matchesAssignment =
        assignmentFilter === "all" || s.assignedAgentCount === 0;
      return matchesSource && matchesSearch && matchesAssignment;
    })
  );
  const text = (key: string) => t(`agentSkills.${key}`);
  async function load() {
    setLoading(true);
    try {
      setSkills(await fetchRegistrySkills());
      setError("");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }
  useEffect(() => {
    void load();
    const changed = () => {
      setGrant(null);
      void load();
    };
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
    return () =>
      window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
  }, [i18n.resolvedLanguage]);
  async function sync() {
    setBusy(true);
    try {
      await updateRegistrySkills();
      notifyCapabilityResourcesChanged();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  async function remove() {
    if (!uninstall) return;
    setBusy(true);
    try {
      await uninstallRegistrySkill(uninstall.skillName);
      setUninstall(null);
      notifyCapabilityResourcesChanged();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      {error ? (
        <p role="alert">
          {error}
          <Button variant="outline" onClick={() => void load()}>
            {text("retry")}
          </Button>
        </p>
      ) : null}
      <div>
        <SurfaceCard data-settings-flush className="p-0">
          <div className="flex flex-wrap items-center justify-end gap-3 px-4 pb-4">
            <SearchField
              className="w-full max-w-80"
              ariaLabel={text("search")}
              placeholder={text("search")}
              value={search}
              onChange={setSearch}
            />
            <Select
              value={sourceFilter}
              onValueChange={(value) => setSourceFilter(value ?? "all")}
            >
              <SelectTrigger
                className="w-auto min-w-40 max-w-64"
                aria-label={t("installedSkills.columns.source")}
              >
                <SelectValue>
                  {selectedSourceLabel}
                </SelectValue>
              </SelectTrigger>
              <SelectPopup>
                <SelectItem value="all">
                  {t("installedSkills.filters.allSources")}
                </SelectItem>
                {sourceOptions.map((option) => (
                  <SelectItem key={option.value} value={option.value}>
                    {option.label}
                  </SelectItem>
                ))}
              </SelectPopup>
            </Select>
            <div
              role="group"
              aria-label={t("installedSkills.filters.assignment")}
              className="inline-flex w-fit max-w-full flex-wrap items-center gap-0.5 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-1"
            >
              {(["all", "unassigned"] as const).map((value) => {
                const active = assignmentFilter === value;
                return (
                  <Button
                    key={value}
                    size="sm"
                    variant="ghost"
                    aria-pressed={active}
                    onClick={() => setAssignmentFilter(value)}
                    className={cn(
                      "rounded-md border border-transparent",
                      active
                        ? "bg-[var(--color-primary-container)] font-semibold text-[var(--color-on-primary-container)] hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
                        : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-surface-container)] hover:text-[var(--color-on-surface)]"
                    )}
                  >
                    {value === "all"
                      ? t("installedSkills.filters.allAssignments")
                      : t("installedSkills.unassigned")}
                  </Button>
                );
              })}
            </div>
            <div className="flex items-center gap-3">
              <Button variant="outline" disabled={busy} onClick={() => void sync()}>
                {t("installedSkills.actions.update")}
              </Button>
              <Button onClick={() => navigate("/settings/skills/sync")}>
                {t("installedSkills.actions.sync")}
              </Button>
            </div>
          </div>
          <DataTable<RegistrySkillRecord>
            variant="embedded"
            pagination={
              <TablePagination
                itemLabel={t("installedSkills.pagination.itemLabel")}
                {...pagination.paginationProps}
              />
            }
            rows={pagination.visibleItems}
            rowKey={(s) => s.skillName}
            onRowClick={(s) => navigate(`/settings/skills/${encodeURIComponent(s.skillName)}`)}
            emptyState={<p>{loading ? text("loading") : assignmentFilter === "unassigned" ? t("installedSkills.emptyUnassigned") : text("empty")}</p>}
            columns={[
              {
                id: "name",
                header: t("installedSkills.columns.skill"),
                render: (s) => (
                  <div>
                    <Link className="block font-medium hover:underline" to={`/settings/skills/${encodeURIComponent(s.skillName)}`} onClick={(event) => event.stopPropagation()}>{s.skillName}</Link>
                    <span className="text-xs text-[var(--color-on-surface-variant)]">
                      {getSkillSourceRefLabel(s)}
                    </span>
                  </div>
                ),
              },
              {
                id: "source",
                header: t("installedSkills.columns.source"),
                render: (s) => (
                  <Badge variant="outline">
                    {getSkillSourceLabel(s)}
                  </Badge>
                ),
              },
              {
                id: "agents",
                header: text("assignedAgents"),
                render: (s) => (
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="tabular-nums">{s.assignedAgentCount}</span>
                    {s.assignedAgentCount === 0 ? (
                      <Badge variant="warning">
                        {t("installedSkills.unassigned")}
                      </Badge>
                    ) : null}
                  </div>
                ),
              },
              {
                id: "actions",
                header: t("installedSkills.columns.action"),
                render: (s) => (
                  <div className="flex gap-1">
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <Button
                            size="icon"
                            variant="ghost"
                            aria-label={text("assignAgents")}
                            disabled={busy || !s.available}
                            onClick={(e) => {
                              e.stopPropagation();
                              setGrant(s);
                            }}
                          />
                        }
                      >
                        <Users size={16} aria-hidden="true" />
                      </TooltipTrigger>
                      <TooltipContent>{text("assignAgents")}</TooltipContent>
                    </Tooltip>
                    {!s.providerPackId ? (
                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <Button
                              size="icon"
                              variant="ghost"
                              className="text-destructive hover:text-destructive"
                              aria-label={t("installedSkills.actions.uninstall")}
                              disabled={busy}
                              onClick={(e) => {
                                e.stopPropagation();
                                setUninstall(s);
                              }}
                            />
                          }
                        >
                          <Trash2 size={16} aria-hidden="true" />
                        </TooltipTrigger>
                        <TooltipContent>
                          {t("installedSkills.actions.uninstall")}
                        </TooltipContent>
                      </Tooltip>
                    ) : null}
                  </div>
                ),
              },
            ]}
          />
        </SurfaceCard>
      </div>
      {grant ? (
        <SkillAgentGrants
          skill={grant}
          onClose={() => setGrant(null)}
          onSaved={() => {
            setGrant(null);
            notifyCapabilityResourcesChanged();
          }}
        />
      ) : null}
      {uninstall ? (
        <Dialog
          open
          disablePointerDismissal
          onOpenChange={(o) => {
            if (!o && !busy) setUninstall(null);
          }}
        >
          <DialogContent>
            <DialogHeader>
              <DialogTitle>
                {t("installedSkills.actions.uninstall")} {uninstall.skillName}
              </DialogTitle>
              <DialogDescription>{text("uninstallHint")}</DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button
                variant="outline"
                disabled={busy}
                onClick={() => setUninstall(null)}
              >
                {text("cancel")}
              </Button>
              <Button disabled={busy} onClick={() => void remove()}>
                {t("installedSkills.actions.uninstall")}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      ) : null}
    </>
  );
}
