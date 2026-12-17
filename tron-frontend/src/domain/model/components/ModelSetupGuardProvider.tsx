import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";

import { fetchWorkspaceSystemAgents } from "@/domain/agent/api";
import { listWorkspaceSystemAgentsMock } from "@/domain/agent/mock";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useModelReadiness } from "@/domain/model/hooks/useModelReadiness";
import {
  resolveModelSetupGuideContent,
  useModelSetupNavigation,
} from "@/domain/model/components/ModelSetupGuide";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { useAppShellStore } from "@/store/appShellStore";
import { useProfileStore } from "@/store/profileStore";
import { useTabStore } from "@/store/tabStore";

interface ModelSetupGuardContextValue {
  chatReady: boolean;
  autoChatReady: boolean;
  hasAvailableSystemAgent: boolean;
  ensureChatModelReady: (options?: { allowSystemAgents?: boolean }) => boolean;
  openSetupGuide: () => void;
}

const ModelSetupGuardContext = createContext<ModelSetupGuardContextValue>({
  chatReady: true,
  autoChatReady: true,
  hasAvailableSystemAgent: false,
  ensureChatModelReady: () => true,
  openSetupGuide: () => {},
});

export function useModelSetupGuard() {
  return useContext(ModelSetupGuardContext);
}

export function ModelSetupGuardProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation("pages");
  const [dialogOpen, setDialogOpen] = useState(false);
  const profileStatus = useProfileStore((state) => state.status);
  const tabWorkspaceCode = useTabStore((state) => state.workspaceCode);
  const selectedWorkspaceCode = useAppShellStore(
    (state) => state.selectedSecondarySpaceId || state.selectedPrimarySpaceId,
  );
  const workspaceCode = tabWorkspaceCode || selectedWorkspaceCode;

  const readinessQuery = useModelReadiness();
  const readiness = readinessQuery.data ?? null;

  const systemAgentsQuery = useQuery({
    queryKey: ["model-setup-guard", "system-agents", workspaceCode],
    queryFn: () => (
      getServiceDataSource("agent") === "api"
        ? fetchWorkspaceSystemAgents(workspaceCode)
        : Promise.resolve(listWorkspaceSystemAgentsMock(workspaceCode))
    ),
    enabled: profileStatus === "ready" && Boolean(workspaceCode),
    staleTime: 30_000,
    refetchOnWindowFocus: true,
  });

  const hasAvailableSystemAgent = useMemo(
    () => (systemAgentsQuery.data ?? []).some((agent) => agent.available && agent.enabled),
    [systemAgentsQuery.data],
  );

  const navigateToSetup = useModelSetupNavigation(() => setDialogOpen(false));

  const ensureChatModelReady = useCallback(
    (options?: { allowSystemAgents?: boolean }) => {
      if (!readiness || readiness.chatReady) return true;
      if (options?.allowSystemAgents !== false && hasAvailableSystemAgent) return true;
      setDialogOpen(true);
      return false;
    },
    [hasAvailableSystemAgent, readiness],
  );

  const openSetupGuide = useCallback(() => {
    setDialogOpen(true);
  }, []);

  const guideContent = useMemo(
    () => (readiness && !readiness.chatReady
      ? resolveModelSetupGuideContent(readiness, { mode: "chat", t })
      : null),
    [readiness, t],
  );

  const contextValue = useMemo<ModelSetupGuardContextValue>(
    () => ({
      chatReady: readiness?.chatReady ?? true,
      autoChatReady: readiness?.autoChatReady ?? true,
      hasAvailableSystemAgent,
      ensureChatModelReady,
      openSetupGuide,
    }),
    [readiness?.autoChatReady, readiness?.chatReady, hasAvailableSystemAgent, ensureChatModelReady, openSetupGuide],
  );

  return (
    <ModelSetupGuardContext.Provider value={contextValue}>
      {children}
      {guideContent ? (
        <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
          <DialogContent
            className="sm:max-w-[460px]"
            data-testid="tron-model-setup-dialog"
          >
            <DialogHeader>
              <DialogTitle>{guideContent.title}</DialogTitle>
              <DialogDescription className="leading-relaxed">
                {guideContent.description}
              </DialogDescription>
            </DialogHeader>
            {readiness?.status === "NO_PROVIDER" ? (
              <ul className="space-y-1.5 rounded-lg bg-[var(--color-surface-container-low)] px-3.5 py-2.5 text-xs text-[var(--color-on-surface-variant)]">
                <li>{t("modelSetupGuide.dialogHints.customOrPreset")}</li>
                {readiness.personAiPackActive ? (
                  <li>{t("modelSetupGuide.dialogHints.personAi")}</li>
                ) : null}
              </ul>
            ) : null}
            <DialogFooter className="gap-2">
              {guideContent.actions.map((action) => (
                <Button
                  key={action.key}
                  variant="default"
                  {...(action.primaryInDialog ? { "data-dialog-primary": "" } : {})}
                  onClick={() => navigateToSetup(action.path)}
                >
                  {action.label}
                </Button>
              ))}
            </DialogFooter>
          </DialogContent>
        </Dialog>
      ) : null}
    </ModelSetupGuardContext.Provider>
  );
}
