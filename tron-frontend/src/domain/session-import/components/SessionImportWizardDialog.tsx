import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  FolderGit2,
  LoaderCircle,
  RotateCcw,
  XCircle,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { useToast } from "@/components/ui/toast";
import { SearchField } from "@/components/search-field";
import { InfoTooltip } from "@/components/info-tooltip";
import { listDirectories, type DirectoryRecord } from "@/domain/directory/api/directoryApi";
import { useAppShellStore } from "@/store/appShellStore";
import { getUserTimeZone } from "@/shared/lib/userTimeZone";
import { cn } from "@/lib/utils";
import {
  cancelSessionImportJob,
  createSessionImportJob,
  discoverExternalSessions,
  fetchSessionImportJob,
  type DetectedSourceSummary,
  type DiscoveredExternalSession,
  type DiscoveredWorkspaceGroup,
  type DuplicateImportPolicy,
  type SessionImportJobResponse,
  type SessionImportProvider,
  type SessionImportWorkspaceMapping,
} from "@/domain/session-import/api/sessionImportApi";

const ALL_PROVIDERS: SessionImportProvider[] = ["opencode", "codex", "dsh"];

export interface SessionImportWizardDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  mode: "onboarding" | "manage";
  initialDetectedSources?: DetectedSourceSummary[];
  onCompleted?: () => void;
  onDismissOnboarding?: () => void | Promise<void>;
}

function sessionSelectionKey(provider: SessionImportProvider, externalSessionId: string) {
  return `${provider}:${externalSessionId}`;
}

function formatTimestamp(value: number) {
  if (!value) return "";
  return new Date(value).toLocaleString(
    document.documentElement.lang || undefined,
    { timeZone: getUserTimeZone() },
  );
}

function providerBadgeVariant(provider: SessionImportProvider): "info" | "secondary" | "warning" {
  if (provider === "codex") return "info";
  if (provider === "dsh") return "warning";
  return "secondary";
}

export function SessionImportWizardDialog({
  open,
  onOpenChange,
  mode,
  initialDetectedSources,
  onCompleted,
  onDismissOnboarding,
}: SessionImportWizardDialogProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const queryClient = useQueryClient();
  const selectedSpace = useAppShellStore((state) => state.selectedSecondarySpaceId || state.selectedPrimarySpaceId);

  const [step, setStep] = useState<1 | 2 | 3 | 4>(1);
  const [discovering, setDiscovering] = useState(false);
  const [discoverError, setDiscoverError] = useState("");
  const [sources, setSources] = useState<DetectedSourceSummary[]>(() => initialDetectedSources ?? []);
  const [sourceErrors, setSourceErrors] = useState<Partial<Record<SessionImportProvider, string | null>>>({});
  const [selectedProviders, setSelectedProviders] = useState<Set<SessionImportProvider>>(
    () => new Set(ALL_PROVIDERS),
  );
  const [hideAlreadyImported, setHideAlreadyImported] = useState(true);

  const [workspaceGroups, setWorkspaceGroups] = useState<DiscoveredWorkspaceGroup[]>([]);
  const [tronDirectories, setTronDirectories] = useState<DirectoryRecord[]>([]);
  const [targetSpaceCode, setTargetSpaceCode] = useState("");
  const [activeGroupKey, setActiveGroupKey] = useState("");
  const [selectedSessionKeys, setSelectedSessionKeys] = useState<Set<string>>(() => new Set());
  const [duplicatePolicy, setDuplicatePolicy] = useState<DuplicateImportPolicy>("SKIP");
  const [sessionSearch, setSessionSearch] = useState("");
  const [regularSearch, setRegularSearch] = useState("");

  const [startingJob, setStartingJob] = useState(false);
  const [cancellingJob, setCancellingJob] = useState(false);
  const [jobState, setJobState] = useState<SessionImportJobResponse | null>(null);
  const [jobError, setJobError] = useState("");
  const completionNotifiedRef = useRef(false);

  const providerLabel = useCallback(
    (provider: SessionImportProvider) => t(`sessionImport.providers.${provider}`),
    [t],
  );

  const runDiscover = useCallback(async () => {
    setDiscovering(true);
    setDiscoverError("");
    try {
      const discoverRes = await discoverExternalSessions({
        workspaceCode: selectedSpace || undefined,
        providers: ALL_PROVIDERS,
      });
      const directories = (await listDirectories(discoverRes.workspaceCode).catch(() => []))
        .filter((directory) => directory.available && directory.executionHost === "server");
      setTargetSpaceCode(discoverRes.workspaceCode);
      setTronDirectories(directories);
      setSources(discoverRes.sources.map((src) => ({
        provider: src.provider,
        available: src.available,
        rootPath: src.rootPath,
        workspaceCount: src.workspaceCount,
        sessionCount: src.sessionCount,
      })));
      const errMap: Partial<Record<SessionImportProvider, string | null>> = {};
      for (const src of discoverRes.sources) {
        errMap[src.provider] = src.error;
      }
      setSourceErrors(errMap);

      const availableProviders = discoverRes.sources
        .filter((src) => src.available && src.sessionCount > 0)
        .map((src) => src.provider);
      setSelectedProviders(
        new Set(availableProviders.length > 0 ? availableProviders : ALL_PROVIDERS),
      );

      setWorkspaceGroups(discoverRes.workspaceGroups);

      const nextSelected = new Set<string>();
      for (const group of discoverRes.workspaceGroups) {
        for (const session of group.sessions) {
          if (!session.alreadyImported) {
            nextSelected.add(sessionSelectionKey(session.provider, session.externalSessionId));
          }
        }
      }
      setSelectedSessionKeys(nextSelected);
      setActiveGroupKey(discoverRes.workspaceGroups.find((g) => !g.isDefaultBucket)?.groupKey ?? "");
    } catch (error) {
      const message = error instanceof Error ? error.message : t("sessionImport.errors.discoverFailed");
      setDiscoverError(message);
    } finally {
      setDiscovering(false);
    }
  }, [selectedSpace, t]);

  useEffect(() => {
    if (!open) return;
    setStep(1);
    setJobState(null);
    setJobError("");
    setSessionSearch("");
    setRegularSearch("");
    completionNotifiedRef.current = false;
    setDuplicatePolicy("SKIP");
    void runDiscover();
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps

  const visibleSessionForFilter = useCallback(
    (session: DiscoveredExternalSession) => {
      if (!selectedProviders.has(session.provider)) return false;
      if (hideAlreadyImported && session.alreadyImported) return false;
      return true;
    },
    [hideAlreadyImported, selectedProviders],
  );

  const visibleWorkspaceGroups = useMemo(() => {
    return workspaceGroups
      .filter((group) => !group.isDefaultBucket)
      .map((group) => ({
        ...group,
        visibleSessions: group.sessions.filter(visibleSessionForFilter),
      }))
      .filter((group) => group.visibleSessions.length > 0);
  }, [workspaceGroups, visibleSessionForFilter]);

  const visibleRegularGroup = useMemo(() => {
    const defaultGroup = workspaceGroups.find((group) => group.isDefaultBucket);
    if (!defaultGroup) return null;
    const visibleSessions = defaultGroup.sessions.filter(visibleSessionForFilter);
    if (visibleSessions.length === 0) return null;
    return {
      ...defaultGroup,
      visibleSessions,
    };
  }, [workspaceGroups, visibleSessionForFilter]);

  const allVisibleGroups = useMemo(() => {
    return visibleRegularGroup
      ? [...visibleWorkspaceGroups, visibleRegularGroup]
      : visibleWorkspaceGroups;
  }, [visibleWorkspaceGroups, visibleRegularGroup]);

  useEffect(() => {
    if (!visibleWorkspaceGroups.length) {
      setActiveGroupKey("");
      return;
    }
    if (!visibleWorkspaceGroups.some((group) => group.groupKey === activeGroupKey)) {
      setActiveGroupKey(visibleWorkspaceGroups[0].groupKey);
    }
  }, [activeGroupKey, visibleWorkspaceGroups]);

  const activeGroup = useMemo(
    () => visibleWorkspaceGroups.find((group) => group.groupKey === activeGroupKey) ?? null,
    [activeGroupKey, visibleWorkspaceGroups],
  );

  const filteredGroupSessions = useMemo(() => {
    if (!activeGroup) return [];
    const q = sessionSearch.trim().toLowerCase();
    if (!q) return activeGroup.visibleSessions;
    return activeGroup.visibleSessions.filter((session) =>
      [session.title, session.cwd ?? "", session.externalSessionId]
        .join(" ")
        .toLowerCase()
        .includes(q),
    );
  }, [activeGroup, sessionSearch]);

  const filteredRegularSessions = useMemo(() => {
    if (!visibleRegularGroup) return [];
    const q = regularSearch.trim().toLowerCase();
    if (!q) return visibleRegularGroup.visibleSessions;
    return visibleRegularGroup.visibleSessions.filter((session) =>
      [session.title, session.cwd ?? "", session.externalSessionId]
        .join(" ")
        .toLowerCase()
        .includes(q),
    );
  }, [regularSearch, visibleRegularGroup]);

  const selectedSessionsList = useMemo(() => {
    const items: Array<{ provider: SessionImportProvider; externalSessionId: string; groupKey: string; alreadyImported: boolean }> = [];
    for (const group of allVisibleGroups) {
      for (const session of group.visibleSessions) {
        const key = sessionSelectionKey(session.provider, session.externalSessionId);
        if (selectedSessionKeys.has(key)) {
          items.push({
            provider: session.provider,
            externalSessionId: session.externalSessionId,
            groupKey: group.groupKey,
            alreadyImported: session.alreadyImported,
          });
        }
      }
    }
    return items;
  }, [allVisibleGroups, selectedSessionKeys]);

  // Poll running job every 500ms
  useEffect(() => {
    if (!open || step !== 4 || !jobState || jobState.status !== "RUNNING") return;
    let active = true;
    const timer = window.setInterval(() => {
      void fetchSessionImportJob(jobState.jobId)
        .then((next) => {
          if (active) {
            setJobState(next);
            setJobError("");
          }
        })
        .catch((error) => {
          if (active) {
            setJobError(error instanceof Error ? error.message : t("sessionImport.errors.pollFailed"));
          }
        });
    }, 500);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [jobState, open, step, t]);

  // Side effects when job finishes
  useEffect(() => {
    if (!jobState || jobState.status === "RUNNING") return;
    if (completionNotifiedRef.current) return;
    if (jobState.succeeded > 0 || jobState.createdWorkspaces.length > 0) {
      completionNotifiedRef.current = true;
      window.dispatchEvent(new Event("tron:chat-session-updated"));
      if (jobState.createdWorkspaces.length > 0) {
        window.dispatchEvent(new Event("tron:directories-changed"));
      }
      void queryClient.invalidateQueries({ queryKey: ["chat-sessions"] });
      onCompleted?.();
    }
  }, [jobState, onCompleted, queryClient]);

  const handleCloseAttempt = useCallback(async (nextOpen: boolean) => {
    if (!nextOpen) {
      if (startingJob || jobState?.status === "RUNNING") return;
      if (mode === "onboarding" && !jobState?.succeeded) {
        await onDismissOnboarding?.();
      }
    }
    onOpenChange(nextOpen);
  }, [mode, onDismissOnboarding, onOpenChange, startingJob, jobState]);

  const toggleProvider = (provider: SessionImportProvider) => {
    setSelectedProviders((current) => {
      const next = new Set(current);
      if (next.has(provider)) next.delete(provider);
      else next.add(provider);
      return next;
    });
  };

  const toggleSession = (session: DiscoveredExternalSession) => {
    const key = sessionSelectionKey(session.provider, session.externalSessionId);
    setSelectedSessionKeys((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const selectAllInActiveGroup = (selectAll: boolean) => {
    if (!activeGroup) return;
    setSelectedSessionKeys((current) => {
      const next = new Set(current);
      for (const session of filteredGroupSessions) {
        const key = sessionSelectionKey(session.provider, session.externalSessionId);
        if (selectAll) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  };

  const toggleSourceGroup = (group: (typeof visibleWorkspaceGroups)[number], checked: boolean) => {
    setSelectedSessionKeys((current) => {
      const next = new Set(current);
      for (const session of group.visibleSessions) {
        const key = sessionSelectionKey(session.provider, session.externalSessionId);
        if (checked) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  };

  const toggleAllSourceGroups = (checked: boolean) => {
    setSelectedSessionKeys((current) => {
      const next = new Set(current);
      for (const group of visibleWorkspaceGroups) {
        for (const session of group.visibleSessions) {
          const key = sessionSelectionKey(session.provider, session.externalSessionId);
          if (checked) next.add(key);
          else next.delete(key);
        }
      }
      return next;
    });
  };

  const selectAllRegularSessions = (selectAll: boolean) => {
    setSelectedSessionKeys((current) => {
      const next = new Set(current);
      for (const session of filteredRegularSessions) {
        const key = sessionSelectionKey(session.provider, session.externalSessionId);
        if (selectAll) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  };

  const startImportJob = async (
    selectionsOverride?: Array<{ provider: SessionImportProvider; externalSessionId: string; groupKey: string }>,
  ) => {
    if (startingJob || !targetSpaceCode) return;
    const selections = selectionsOverride ?? selectedSessionsList.map(({ provider, externalSessionId, groupKey }) => ({
      provider,
      externalSessionId,
      groupKey,
    }));
    if (!selections.length) return;

    const usedGroupKeys = new Set(selections.map((item) => item.groupKey));
    const workspaceMappings: SessionImportWorkspaceMapping[] = [...usedGroupKeys].map((groupKey) => {
      const createdWorkspace = selectionsOverride
        ? jobState?.createdWorkspaces.find((workspace) => workspace.groupKey === groupKey)
        : undefined;
      if (createdWorkspace) {
        return { groupKey, mode: "EXISTING", targetDirectoryCode: createdWorkspace.directoryCode };
      }
      const group = workspaceGroups.find((item) => item.groupKey === groupKey);
      if (!group || group.isDefaultBucket) {
        return { groupKey, mode: "QUICK_CHAT" };
      }
      if (group.matchedDirectoryCode) {
        return {
          groupKey,
          mode: "EXISTING",
          targetDirectoryCode: group.matchedDirectoryCode,
        };
      }
      if (group.canRegister && group.canonicalPath) {
        return { groupKey, mode: "CREATE", name: group.displayName, path: group.canonicalPath };
      }
      return { groupKey, mode: "QUICK_CHAT" };
    });

    setStartingJob(true);
    setJobError("");
    completionNotifiedRef.current = false;
    try {
      const created = await createSessionImportJob({
        workspaceCode: targetSpaceCode,
        workspaceMappings,
        selections,
        duplicatePolicy,
      });
      setStep(4);
      setJobState({
        jobId: created.jobId,
        status: "RUNNING",
        processed: 0,
        total: created.total,
        succeeded: 0,
        skipped: 0,
        failed: 0,
        createdWorkspaces: [],
        items: [],
      });
    } catch (error) {
      const message = error instanceof Error ? error.message : t("sessionImport.errors.startFailed");
      setJobError(message);
      toast.error(message);
    } finally {
      setStartingJob(false);
    }
  };

  const handleCancelJob = async () => {
    if (!jobState || jobState.status !== "RUNNING" || cancellingJob) return;
    setCancellingJob(true);
    try {
      await cancelSessionImportJob(jobState.jobId);
      const next = await fetchSessionImportJob(jobState.jobId);
      setJobState(next);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("sessionImport.errors.cancelFailed"));
    } finally {
      setCancellingJob(false);
    }
  };

  const handleRetryFailed = () => {
    if (!jobState) return;
    const failedKeys = new Set(
      jobState.items
        .filter((item) => item.status === "FAILED")
        .map((item) => sessionSelectionKey(item.provider, item.externalSessionId)),
    );
    const retrySelections: Array<{ provider: SessionImportProvider; externalSessionId: string; groupKey: string }> = [];
    for (const group of workspaceGroups) {
      for (const session of group.sessions) {
        if (failedKeys.has(sessionSelectionKey(session.provider, session.externalSessionId))) {
          retrySelections.push({
            provider: session.provider,
            externalSessionId: session.externalSessionId,
            groupKey: group.groupKey,
          });
        }
      }
    }
    if (retrySelections.length > 0) {
      void startImportJob(retrySelections);
    }
  };

  const matchedActiveDirectory = activeGroup?.matchedDirectoryCode
    ? tronDirectories.find((directory) => directory.directoryCode === activeGroup.matchedDirectoryCode)
    : undefined;
  const progressPercent = jobState && jobState.total > 0
    ? Math.min(100, Math.round((jobState.processed / jobState.total) * 100))
    : 0;

  return (
    <Dialog open={open} onOpenChange={(nextOpen) => void handleCloseAttempt(nextOpen)}>
      <DialogContent className="sm:max-w-4xl max-h-[88vh] flex flex-col overflow-hidden">
        <DialogHeader>
          <div className="flex items-center justify-between gap-3 pr-6">
            <div className="flex items-center gap-2">
              <DialogTitle>
                <span className="inline-flex items-center gap-1.5">
                  {mode === "onboarding" ? t("sessionImport.onboardingTitle") : t("sessionImport.title")}
                  <InfoTooltip
                    ariaLabel={t("sessionImport.description")}
                    variant="icon"
                  >
                    {t("sessionImport.description")}
                  </InfoTooltip>
                </span>
              </DialogTitle>
            </div>
            <div className="flex items-center gap-1.5 text-xs text-[var(--color-on-surface-variant)]">
              <Badge variant={step === 1 ? "default" : "outline"} size="sm">1. {t("sessionImport.steps.sources")}</Badge>
              <Badge variant={step === 2 ? "default" : "outline"} size="sm">2. {t("sessionImport.steps.workspaces")}</Badge>
              <Badge variant={step === 3 ? "default" : "outline"} size="sm">3. {t("sessionImport.steps.regularSessions")}</Badge>
              <Badge variant={step === 4 ? "default" : "outline"} size="sm">4. {t("sessionImport.steps.progress")}</Badge>
            </div>
          </div>
          {mode === "onboarding" && (
            <DialogDescription>{t("sessionImport.onboardingDescription")}</DialogDescription>
          )}
        </DialogHeader>

        <div className="min-h-0 flex-1 overflow-y-auto py-1">
          {step === 1 && (
            <div className="space-y-4">
              {discoverError && (
                <div className="flex items-center gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive">
                  <AlertTriangle className="size-4 shrink-0" aria-hidden="true" />
                  <span>{discoverError}</span>
                </div>
              )}

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                {ALL_PROVIDERS.map((provider) => {
                  const summary = sources.find((s) => s.provider === provider);
                  const checked = selectedProviders.has(provider);
                  const available = Boolean(summary?.available);
                  const providerErr = sourceErrors[provider];
                  return (
                    <button
                      key={provider}
                      type="button"
                      disabled={discovering}
                      onClick={() => toggleProvider(provider)}
                      className={cn(
                        "flex flex-col items-start gap-2 rounded-xl border p-3.5 text-left transition",
                        checked
                          ? "border-primary bg-primary/5 ring-1 ring-primary/30"
                          : "border-[var(--color-outline-variant)] bg-[var(--color-surface)] hover:bg-[var(--color-hover-surface)]",
                      )}
                    >
                      <div className="flex w-full items-center justify-between gap-2">
                        <span className="font-medium text-sm">{providerLabel(provider)}</span>
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => {}}
                          aria-label={providerLabel(provider)}
                          className="size-4 accent-primary pointer-events-none"
                        />
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Badge variant={available ? "success" : "outline"} size="sm">
                          {available ? t("sessionImport.sourceAvailable") : t("sessionImport.sourceUnavailable")}
                        </Badge>
                        {summary && (
                          <span className="text-xs text-[var(--color-on-surface-variant)]">
                            {t("sessionImport.sourceCounts", {
                              sessions: summary.sessionCount,
                              workspaces: summary.workspaceCount,
                            })}
                          </span>
                        )}
                      </div>
                      <p className="w-full truncate text-[11px] text-[var(--color-on-surface-variant)]" title={summary?.rootPath ?? ""}>
                        {summary?.rootPath || t("sessionImport.noPathDetected")}
                      </p>
                      {providerErr && (
                        <p className="w-full truncate text-[11px] text-destructive" title={providerErr}>
                          {providerErr}
                        </p>
                      )}
                    </button>
                  );
                })}
              </div>

            </div>
          )}

          {step === 2 && (
            <div className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--color-outline-variant)] px-3.5 py-2.5">
              <div className="space-y-0.5">
                <Label htmlFor="hide-already-imported" className="text-sm font-medium">
                  {t("sessionImport.hideAlreadyImported")}
                </Label>
              </div>
              <Switch
                id="hide-already-imported"
                checked={hideAlreadyImported}
                onCheckedChange={setHideAlreadyImported}
              />
            </div>
            <div className="grid min-h-[380px] grid-cols-1 gap-3 md:grid-cols-[280px_1fr]">
              {/* Left: Workspace groups */}
              <div className="flex flex-col rounded-xl border border-[var(--color-outline-variant)] bg-[var(--color-surface)] overflow-hidden">
                <div className="flex items-center justify-between gap-2 border-b border-[var(--color-outline-variant)] px-3 py-2">
                  <span className="text-xs font-medium text-[var(--color-on-surface-variant)]">
                    {t("sessionImport.candidateWorkspaces", { count: visibleWorkspaceGroups.length })}
                  </span>
                  <div className="flex gap-1">
                    <Button type="button" variant="ghost" size="sm" onClick={() => toggleAllSourceGroups(true)}>
                      {t("sessionImport.selectAllSourceWorkspaces")}
                    </Button>
                    <Button type="button" variant="ghost" size="sm" onClick={() => toggleAllSourceGroups(false)}>
                      {t("sessionImport.clearSourceWorkspaceSelection")}
                    </Button>
                  </div>
                </div>
                <div className="flex-1 overflow-y-auto p-1.5 space-y-1 max-h-[360px]">
                  {visibleWorkspaceGroups.length === 0 ? (
                    <p className="p-4 text-center text-xs text-[var(--color-on-surface-variant)]">
                      {t("sessionImport.noWorkspaceSessions")}
                    </p>
                  ) : (
                    visibleWorkspaceGroups.map((group) => {
                      const isActive = group.groupKey === activeGroupKey;
                      const selectedInGroup = group.visibleSessions.filter((s) =>
                        selectedSessionKeys.has(sessionSelectionKey(s.provider, s.externalSessionId)),
                      ).length;
                      const groupChecked = selectedInGroup > 0 && selectedInGroup === group.visibleSessions.length;
                      const groupIndeterminate = selectedInGroup > 0 && selectedInGroup < group.visibleSessions.length;
                      return (
                        <div
                          key={group.groupKey}
                          className={cn(
                            "flex items-start gap-2 rounded-lg px-2.5 py-2 transition",
                            isActive
                              ? "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]"
                              : "hover:bg-[var(--color-hover-surface)]",
                          )}
                        >
                          <input
                            type="checkbox"
                            checked={groupChecked}
                            ref={(el) => {
                              if (el) el.indeterminate = groupIndeterminate;
                            }}
                            onChange={(event) => toggleSourceGroup(group, event.target.checked)}
                            aria-label={t("sessionImport.selectSourceWorkspace", {
                              name: group.displayName,
                            })}
                            className="mt-1 size-4 shrink-0 accent-primary"
                          />
                          <button
                            type="button"
                            onClick={() => setActiveGroupKey(group.groupKey)}
                            className="flex min-w-0 flex-1 flex-col gap-1 text-left"
                          >
                            <span className="flex items-center justify-between gap-2">
                              <span className="truncate text-xs font-medium">
                                {group.displayName}
                              </span>
                              <Badge variant={selectedInGroup > 0 ? "default" : "outline"} size="sm">
                                {selectedInGroup}/{group.visibleSessions.length}
                              </Badge>
                            </span>
                            {group.canonicalPath && (
                              <span className="truncate text-[11px] opacity-75" title={group.canonicalPath}>
                                {group.canonicalPath}
                              </span>
                            )}
                            <span className="flex flex-wrap gap-1 pt-0.5">
                              <Badge variant={group.matchedDirectoryCode ? "success" : "outline"} size="sm">
                                {group.matchedDirectoryCode
                                  ? t("sessionImport.autoReuseWorkspace")
                                  : t("sessionImport.autoCreateWorkspace")}
                              </Badge>
                              {group.providers
                                .filter((p) => selectedProviders.has(p))
                                .map((provider) => (
                                  <Badge key={provider} variant={providerBadgeVariant(provider)} size="sm">
                                    {providerLabel(provider)}
                                  </Badge>
                                ))}
                            </span>
                          </button>
                        </div>
                      );
                    })
                  )}
                </div>
              </div>

              {/* Right: Auto workspace target + Sessions */}
              <div className="flex flex-col rounded-xl border border-[var(--color-outline-variant)] overflow-hidden">
                {activeGroup ? (
                  <>
                    <div className="space-y-2.5 border-b border-[var(--color-outline-variant)] bg-muted/30 p-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-1.5 text-xs font-medium">
                          <FolderGit2 className="size-3.5 text-[var(--color-on-surface-variant)]" aria-hidden="true" />
                          <span>
                            {activeGroup.matchedDirectoryCode
                              ? t("sessionImport.willReuseWorkspace", {
                                name: matchedActiveDirectory?.name || activeGroup.displayName,
                              })
                              : t("sessionImport.willCreateWorkspace", {
                                name: activeGroup.displayName,
                              })}
                          </span>
                        </div>
                        <div className="flex items-center gap-1">
                          <Button type="button" variant="ghost" size="sm" onClick={() => selectAllInActiveGroup(true)}>
                            {t("sessionImport.selectAll")}
                          </Button>
                          <Button type="button" variant="ghost" size="sm" onClick={() => selectAllInActiveGroup(false)}>
                            {t("sessionImport.selectNone")}
                          </Button>
                        </div>
                      </div>
                      <SearchField
                        value={sessionSearch}
                        onChange={setSessionSearch}
                        placeholder={t("sessionImport.searchSessionsPlaceholder")}
                      />
                    </div>

                    <div className="flex-1 overflow-y-auto divide-y divide-[var(--color-outline-variant)] max-h-[260px]">
                      {filteredGroupSessions.map((session) => {
                        const key = sessionSelectionKey(session.provider, session.externalSessionId);
                        const checked = selectedSessionKeys.has(key);
                        return (
                          <div key={key} className="p-3 hover:bg-[var(--color-hover-surface)]/50 transition">
                            <div className="flex items-start gap-2.5">
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleSession(session)}
                                aria-label={session.title || session.externalSessionId}
                                className="mt-1 size-4 accent-primary"
                              />
                              <div className="min-w-0 flex-1 space-y-1">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="truncate text-sm font-medium">
                                    {session.title || session.externalSessionId}
                                  </span>
                                  <Badge variant={providerBadgeVariant(session.provider)} size="sm">
                                    {providerLabel(session.provider)}
                                  </Badge>
                                  {session.alreadyImported && (
                                    <Badge variant="outline" size="sm">
                                      {t("sessionImport.alreadyImported")}
                                    </Badge>
                                  )}
                                </div>
                                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-[var(--color-on-surface-variant)]">
                                  <span>{t("sessionImport.turnCount", { count: session.turnCount })}</span>
                                  {session.updatedAt > 0 && <span>{formatTimestamp(session.updatedAt)}</span>}
                                  {session.cwd && (
                                    <span className="truncate max-w-[260px]" title={session.cwd}>
                                      {session.cwd}
                                    </span>
                                  )}
                                </div>
                              </div>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </>
                ) : (
                  <div className="flex flex-1 items-center justify-center p-6 text-xs text-[var(--color-on-surface-variant)]">
                    {t("sessionImport.selectWorkspacePrompt")}
                  </div>
                )}
              </div>
            </div>
            </div>
          )}

          {step === 3 && (
            <div className="space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--color-outline-variant)] px-3.5 py-2.5">
                <div className="space-y-0.5">
                  <Label htmlFor="hide-already-imported-regular" className="text-sm font-medium">
                    {t("sessionImport.hideAlreadyImported")}
                  </Label>
                </div>
                <Switch
                  id="hide-already-imported-regular"
                  checked={hideAlreadyImported}
                  onCheckedChange={setHideAlreadyImported}
                />
              </div>

              <div className="flex flex-col rounded-xl border border-[var(--color-outline-variant)] bg-[var(--color-surface)] overflow-hidden">
                <div className="space-y-2.5 border-b border-[var(--color-outline-variant)] bg-muted/30 p-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="space-y-0.5">
                      <div className="flex items-center gap-2 text-xs font-medium">
                        <span>{t("sessionImport.regularSessionsTitle")}</span>
                        {visibleRegularGroup && (
                          <Badge variant="outline" size="sm">
                            {visibleRegularGroup.visibleSessions.filter((s) =>
                              selectedSessionKeys.has(sessionSelectionKey(s.provider, s.externalSessionId)),
                            ).length}/{visibleRegularGroup.visibleSessions.length}
                          </Badge>
                        )}
                      </div>
                      <p className="text-[11px] text-[var(--color-on-surface-variant)]">
                        {t("sessionImport.regularSessionsHint")}
                      </p>
                    </div>
                    {visibleRegularGroup && (
                      <div className="flex items-center gap-1">
                        <Button type="button" variant="ghost" size="sm" onClick={() => selectAllRegularSessions(true)}>
                          {t("sessionImport.selectAll")}
                        </Button>
                        <Button type="button" variant="ghost" size="sm" onClick={() => selectAllRegularSessions(false)}>
                          {t("sessionImport.selectNone")}
                        </Button>
                      </div>
                    )}
                  </div>
                  {visibleRegularGroup && (
                    <SearchField
                      value={regularSearch}
                      onChange={setRegularSearch}
                      placeholder={t("sessionImport.searchSessionsPlaceholder")}
                    />
                  )}
                </div>

                <div className="flex-1 overflow-y-auto divide-y divide-[var(--color-outline-variant)] max-h-[320px]">
                  {filteredRegularSessions.length === 0 ? (
                    <p className="p-6 text-center text-xs text-[var(--color-on-surface-variant)]">
                      {t("sessionImport.noRegularSessions")}
                    </p>
                  ) : (
                    filteredRegularSessions.map((session) => {
                      const key = sessionSelectionKey(session.provider, session.externalSessionId);
                      const checked = selectedSessionKeys.has(key);
                      return (
                        <div key={key} className="p-3 hover:bg-[var(--color-hover-surface)]/50 transition">
                          <div className="flex items-start gap-2.5">
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={() => toggleSession(session)}
                              aria-label={session.title || session.externalSessionId}
                              className="mt-1 size-4 accent-primary"
                            />
                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="truncate text-sm font-medium">
                                  {session.title || session.externalSessionId}
                                </span>
                                <Badge variant={providerBadgeVariant(session.provider)} size="sm">
                                  {providerLabel(session.provider)}
                                </Badge>
                                {session.alreadyImported && (
                                  <Badge variant="outline" size="sm">
                                    {t("sessionImport.alreadyImported")}
                                  </Badge>
                                )}
                              </div>
                              <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-[var(--color-on-surface-variant)]">
                                <span>{t("sessionImport.turnCount", { count: session.turnCount })}</span>
                                {session.updatedAt > 0 && <span>{formatTimestamp(session.updatedAt)}</span>}
                                {session.cwd && (
                                  <span className="truncate max-w-[260px]" title={session.cwd}>
                                    {session.cwd}
                                  </span>
                                )}
                              </div>
                            </div>
                          </div>
                        </div>
                      );
                    })
                  )}
                </div>
              </div>
            </div>
          )}

          {step === 4 && (
            <div className="space-y-4">
              {jobError && (
                <div className="flex items-center gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive">
                  <AlertTriangle className="size-4 shrink-0" aria-hidden="true" />
                  <span>{jobError}</span>
                </div>
              )}

              {jobState ? (
                <>
                  <div className="space-y-2 rounded-xl border border-[var(--color-outline-variant)] p-3.5">
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <div className="flex items-center gap-2 font-medium">
                        {jobState.status === "RUNNING" && <LoaderCircle className="size-4 animate-spin text-primary" />}
                        {jobState.status === "COMPLETED" && <CheckCircle2 className="size-4 text-emerald-600" />}
                        {(jobState.status === "FAILED" || jobState.status === "CANCELLED") && (
                          <XCircle className="size-4 text-destructive" />
                        )}
                        <span>{t(`sessionImport.jobStatus.${jobState.status}`)}</span>
                      </div>
                      <span className="text-[var(--color-on-surface-variant)]">
                        {jobState.processed} / {jobState.total} ({progressPercent}%)
                      </span>
                    </div>
                    {jobState.currentTitle && (
                      <p className="truncate text-xs text-[var(--color-on-surface-variant)]" role="status">
                        {t("sessionImport.currentSession", { title: jobState.currentTitle })}
                      </p>
                    )}
                    <div className="h-2 w-full overflow-hidden rounded-full bg-muted">
                      <div
                        className="h-full bg-primary transition-all duration-300"
                        style={{ width: `${progressPercent}%` }}
                      />
                    </div>
                    <div className="flex flex-wrap items-center gap-3 text-xs text-[var(--color-on-surface-variant)]">
                      <span>{t("sessionImport.summarySucceeded", { count: jobState.succeeded })}</span>
                      <span>{t("sessionImport.summarySkipped", { count: jobState.skipped })}</span>
                      <span>{t("sessionImport.summaryFailed", { count: jobState.failed })}</span>
                      <span>{t("sessionImport.workspaceCounts", {
                        created: jobState.createdWorkspaces.length,
                        reused: jobState.reusedWorkspaceCount ?? 0,
                      })}</span>
                    </div>
                  </div>

                  {jobState.createdWorkspaces.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5 text-xs">
                      <span className="text-[var(--color-on-surface-variant)]">
                        {t("sessionImport.createdWorkspaces")}:
                      </span>
                      {jobState.createdWorkspaces.map((ws) => (
                        <Badge key={ws.directoryCode} variant="secondary" size="sm">
                          {ws.name}
                        </Badge>
                      ))}
                    </div>
                  )}

                  <div className="max-h-64 overflow-y-auto rounded-xl border border-[var(--color-outline-variant)] divide-y divide-[var(--color-outline-variant)]">
                    {jobState.items.map((item) => (
                      <div
                        key={sessionSelectionKey(item.provider, item.externalSessionId)}
                        className="flex items-center justify-between gap-3 px-3 py-2 text-xs"
                      >
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate font-medium">{item.title || item.externalSessionId}</span>
                            <Badge variant={providerBadgeVariant(item.provider)} size="sm">
                              {providerLabel(item.provider)}
                            </Badge>
                          </div>
                          {item.errorMessage && (
                            <p className="truncate text-destructive" title={item.errorMessage}>
                              {item.errorMessage}
                            </p>
                          )}
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <Badge
                            variant={
                              item.status === "SUCCEEDED"
                                ? "success"
                                : item.status === "SKIPPED"
                                  ? "outline"
                                  : "error"
                            }
                            size="sm"
                          >
                            {t(`sessionImport.itemStatus.${item.status}`)}
                          </Badge>
                        </div>
                      </div>
                    ))}
                  </div>
                </>
              ) : (
                <div className="flex items-center justify-center py-8 text-xs text-[var(--color-on-surface-variant)]">
                  <LoaderCircle className="mr-2 size-4 animate-spin" />
                  {t("sessionImport.starting")}
                </div>
              )}
            </div>
          )}
        </div>

        <DialogFooter>
          {step === 1 && (
            <>
              {mode === "onboarding" ? (
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => void handleCloseAttempt(false)}
                >
                  {t("sessionImport.dismissForNow")}
                </Button>
              ) : (
                <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                  {t("common:actions.cancel")}
                </Button>
              )}
              <Button
                type="button"
                disabled={discovering || selectedProviders.size === 0 || allVisibleGroups.length === 0}
                onClick={() => setStep(2)}
              >
                {t("sessionImport.next")}
              </Button>
            </>
          )}

          {step === 2 && (
            <>
              <Button type="button" variant="outline" onClick={() => setStep(1)}>
                {t("sessionImport.back")}
              </Button>
              <Button type="button" onClick={() => setStep(3)}>
                {t("sessionImport.next")}
              </Button>
            </>
          )}

          {step === 3 && (
            <>
              <Button type="button" variant="outline" disabled={startingJob} onClick={() => setStep(2)}>
                {t("sessionImport.back")}
              </Button>
              <Button
                type="button"
                disabled={selectedSessionsList.length === 0 || startingJob}
                onClick={() => void startImportJob()}
              >
                {startingJob && <LoaderCircle className="size-4 animate-spin" />}
                {t("sessionImport.startImport", { count: selectedSessionsList.length })}
              </Button>
            </>
          )}

          {step === 4 && (
            <>
              {jobState?.status === "RUNNING" ? (
                <Button
                  type="button"
                  variant="destructive"
                  disabled={cancellingJob}
                  onClick={() => void handleCancelJob()}
                >
                  {t("sessionImport.cancelImport")}
                </Button>
              ) : (
                <>
                  {jobState && jobState.failed > 0 && (
                    <Button
                      type="button"
                      variant="outline"
                      disabled={startingJob}
                      onClick={handleRetryFailed}
                    >
                      <RotateCcw className="size-3.5" />
                      {t("sessionImport.retryFailed")}
                    </Button>
                  )}
                  <Button type="button" onClick={() => onOpenChange(false)}>
                    {t("sessionImport.done")}
                  </Button>
                </>
              )}
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
