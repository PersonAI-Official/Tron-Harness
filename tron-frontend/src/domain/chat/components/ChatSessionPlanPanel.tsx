import { CircleAlert, Download, LoaderCircle, Play } from "lucide-react";
import { useTranslation } from "react-i18next";

import { MarkdownContent } from "@/components/markdown-content";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useToast } from "@/components/ui/toast";
import {
  chatSessionPlanStatusVariant,
  downloadChatSessionPlanMarkdown,
  formatChatSessionPlanTime,
  type ChatSessionPlanDetail,
} from "../model/ChatSessionPlan";

export interface ChatSessionPlanPanelProps {
  plan: ChatSessionPlanDetail | null;
  planLoading: boolean;
  planError: string | null;
  planMode: boolean;
  approving: boolean;
  approveDisabled?: boolean;
  onApprovePlan?: () => void;
  onReloadPlan?: () => void;
}

/** Right-panel tab that reads the live persisted plan and offers save-as / execute. */
export function ChatSessionPlanPanel({
  plan,
  planLoading,
  planError,
  planMode,
  approving,
  approveDisabled = false,
  onApprovePlan,
  onReloadPlan,
}: ChatSessionPlanPanelProps) {
  const { t, i18n } = useTranslation("pages");
  const toast = useToast();

  const statusLabel = plan ? t(`chat.management.planArtifacts.status.${plan.status}`) : "";
  const updatedAt = plan ? formatChatSessionPlanTime(plan.updatedAt, i18n.language) : "";
  const showExecute = Boolean(plan && plan.status === "DRAFT" && planMode);

  function handleSaveAs() {
    if (!plan) return;
    try {
      downloadChatSessionPlanMarkdown(plan);
      toast.success(t("chat.management.planArtifacts.saveSuccess"));
    } catch {
      toast.error(t("chat.management.planArtifacts.saveFailed"));
    }
  }

  return (
    <section
      aria-label={t("chat.management.planArtifacts.planTab")}
      data-testid="chat-session-plan-panel"
      className="tron-scrollbar h-full min-h-0 min-w-0 overflow-y-auto overscroll-y-contain p-4"
    >
      <div className="flex min-w-0 flex-col gap-3">
        {planError ? (
          <div role="alert" className="flex items-start justify-between gap-2 rounded-md bg-destructive/8 px-2.5 py-2 text-xs text-[var(--color-error)]">
            <span className="flex min-w-0 items-start gap-1.5">
              <CircleAlert aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />
              <span className="break-words">{planError}</span>
            </span>
            {onReloadPlan ? (
              <Button type="button" variant="outline" size="xs" onClick={onReloadPlan}>
                {t("chat.management.planArtifacts.retry")}
              </Button>
            ) : null}
          </div>
        ) : null}

        {plan ? (
          <div className="flex min-w-0 flex-col gap-3">
            <header className="space-y-1.5">
              <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                <h2 className="min-w-0 break-words text-sm font-semibold leading-snug text-[var(--color-on-surface)]">
                  {plan.title}
                </h2>
                <Badge variant="secondary" className="h-5 shrink-0 rounded px-1.5 text-[11px]">
                  v{plan.revision}
                </Badge>
                <Badge
                  variant={chatSessionPlanStatusVariant(plan.status)}
                  className="h-5 shrink-0 rounded px-1.5 text-[11px]"
                >
                  {statusLabel}
                </Badge>
                {planLoading ? (
                  <LoaderCircle
                    aria-label={t("chat.management.planReview.loading")}
                    className="size-3.5 shrink-0 motion-safe:animate-spin text-[var(--color-on-surface-variant)]"
                  />
                ) : null}
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  className="ml-auto size-7 shrink-0 text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]"
                  aria-label={t("chat.management.planArtifacts.saveAs")}
                  title={t("chat.management.planArtifacts.saveAs")}
                  onClick={handleSaveAs}
                >
                  <Download aria-hidden="true" className="size-3.5" />
                </Button>
              </div>
              {updatedAt ? (
                <p className="text-xs text-[var(--color-on-surface-variant)]">
                  {t("chat.management.planReview.updatedAt", { time: updatedAt })}
                </p>
              ) : null}
            </header>

            {showExecute ? (
              <div className="flex flex-wrap items-center justify-end gap-2">
                <Button
                  type="button"
                  size="sm"
                  className="gap-1.5"
                  onClick={() => onApprovePlan?.()}
                  disabled={approving || approveDisabled || !onApprovePlan}
                  aria-busy={approving}
                >
                  {approving
                    ? <LoaderCircle aria-hidden="true" className="size-3.5 motion-safe:animate-spin" />
                    : <Play aria-hidden="true" className="size-3 fill-current" />}
                  {approving
                    ? t("chat.management.planArtifacts.executing")
                    : t("chat.management.planArtifacts.execute")}
                </Button>
              </div>
            ) : null}
            <div className="min-w-0 rounded-lg border border-[var(--color-outline-variant)]/70 bg-[var(--color-surface)] p-4">
              <MarkdownContent content={plan.content} ariaLabel={plan.title} />
            </div>
          </div>
        ) : planLoading ? (
          <p role="status" className="inline-flex items-center gap-2 text-sm text-[var(--color-on-surface-variant)]">
            <LoaderCircle aria-hidden="true" className="size-4 motion-safe:animate-spin" />
            {t("chat.management.planReview.loading")}
          </p>
        ) : !planError ? (
          <p className="text-sm text-[var(--color-on-surface-variant)]">
            {t("chat.management.planArtifacts.emptyPlan")}
          </p>
        ) : null}
      </div>
    </section>
  );
}
