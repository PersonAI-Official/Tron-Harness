import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router";

import { Button } from "@/components/ui/button";
import type { ModelReadinessSummary } from "@/domain/model/model";
import { cn } from "@/shared/lib/utils";

export interface ModelSetupGuideContent {
  title: string;
  description: string;
  actions: Array<{
    key: string;
    label: string;
    path: string;
    primaryInDialog?: boolean;
  }>;
}

export function resolveModelSetupGuideContent(
  readiness: ModelReadinessSummary,
  options: {
    mode?: "chat" | "auto-route";
    hasAvailableSystemAgent?: boolean;
    t: (key: string) => string;
  },
): ModelSetupGuideContent | null {
  const { mode = "chat", hasAvailableSystemAgent = false, t } = options;

  if (!readiness.chatReady) {
    if (readiness.status === "NO_PROVIDER") {
      const actions: ModelSetupGuideContent["actions"] = [
        {
          key: "addProvider",
          label: t("modelSetupGuide.actions.addProvider"),
          path: "/settings/model-providers/new",
          primaryInDialog: true,
        },
      ];
      if (readiness.personAiPackActive) {
        actions.push({
          key: "connectPersonAi",
          label: t("modelSetupGuide.actions.connectPersonAi"),
          path: "/settings/model-providers/detail?providerCode=PersonAi",
        });
      }
      return {
        title: t("modelSetupGuide.noProvider.title"),
        description: hasAvailableSystemAgent
          ? t("modelSetupGuide.noProvider.descriptionWithSystemAgent")
          : t("modelSetupGuide.noProvider.description"),
        actions,
      };
    }

    const actions: ModelSetupGuideContent["actions"] = [
      {
        key: "manageProviders",
        label: t("modelSetupGuide.actions.manageProviders"),
        path: "/settings/model-providers",
        primaryInDialog: true,
      },
    ];
    if (readiness.personAiPackActive && readiness.personAiStatus === "AuthRequired") {
      actions.push({
        key: "connectPersonAi",
        label: t("modelSetupGuide.actions.connectPersonAi"),
        path: "/settings/model-providers/detail?providerCode=PersonAi",
      });
    }
    return {
      title: t("modelSetupGuide.noAvailableModel.title"),
      description: hasAvailableSystemAgent
        ? t("modelSetupGuide.noAvailableModel.descriptionWithSystemAgent")
        : t("modelSetupGuide.noAvailableModel.description"),
      actions,
    };
  }

  if (mode === "auto-route" && !readiness.autoChatReady) {
    return {
      title: t("modelSetupGuide.autoRouteEmpty.title"),
      description: t("modelSetupGuide.autoRouteEmpty.description"),
      actions: [
        {
          key: "configureAutoRouter",
          label: t("modelSetupGuide.actions.configureAutoRouter"),
          path: "/settings/automatic-routers",
          primaryInDialog: true,
        },
      ],
    };
  }

  return null;
}

export function useModelSetupNavigation(onBeforeNavigate?: () => void) {
  const navigate = useNavigate();
  const { pathname, search } = useLocation();

  return (path: string) => {
    onBeforeNavigate?.();
    navigate(path, {
      state: {
        from: `${pathname}${search}`,
        fromSetupGuide: true,
      },
    });
  };
}

export function ModelSetupGuideNotice({
  readiness,
  variant = "composer",
  mode = "chat",
  hasAvailableSystemAgent = false,
  onBeforeNavigate,
  className,
}: {
  readiness: ModelReadinessSummary;
  variant?: "workspace" | "composer";
  mode?: "chat" | "auto-route";
  hasAvailableSystemAgent?: boolean;
  onBeforeNavigate?: () => void;
  className?: string;
}) {
  const { t } = useTranslation("pages");
  const navigateToSetup = useModelSetupNavigation(onBeforeNavigate);
  const content = resolveModelSetupGuideContent(readiness, {
    mode,
    hasAvailableSystemAgent,
    t,
  });

  if (!content) return null;

  if (variant === "workspace") {
    return (
      <div
        className={cn("flex w-full flex-col items-center text-center", className)}
        data-testid="tron-model-setup-workspace-guide"
      >
        <h1 className="w-fit max-w-[48rem] text-balance text-[clamp(1.5rem,3vw,2.5rem)] font-semibold leading-tight tracking-tight">
          {content.title}
        </h1>
        <p className="mt-3 max-w-[36rem] text-sm leading-relaxed text-[var(--color-on-surface-variant)]">
          {content.description}
        </p>
        <div className="mt-8 flex flex-wrap items-center justify-center gap-3">
          {content.actions.map((action) => (
            <Button
              key={action.key}
              variant="default"
              className="min-h-11 px-6 text-sm"
              onClick={() => navigateToSetup(action.path)}
            >
              {action.label}
            </Button>
          ))}
        </div>
      </div>
    );
  }

  return (
    <div
      role="status"
      data-testid="tron-model-setup-composer-notice"
      className={cn(
        "mx-1 mb-1.5 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-3.5 py-2.5",
        className,
      )}
    >
      <div className="min-w-[14rem] flex-1 space-y-0.5">
        <p className="text-sm font-medium text-[var(--color-on-surface)]">
          {content.title}
        </p>
        <p className="text-xs leading-relaxed text-[var(--color-on-surface-variant)]">
          {content.description}
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {content.actions.map((action) => (
          <Button
            key={action.key}
            size="sm"
            variant="default"
            onClick={() => navigateToSetup(action.path)}
          >
            {action.label}
          </Button>
        ))}
      </div>
    </div>
  );
}
