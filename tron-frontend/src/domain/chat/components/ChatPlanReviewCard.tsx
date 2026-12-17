import { ClipboardList, LoaderCircle, Play } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import type { ChatSessionPlanDetail } from "../model/ChatSessionPlan";

export interface ChatPlanReviewCardProps {
  plan: ChatSessionPlanDetail;
  approving: boolean;
  approveDisabled?: boolean;
  onOpenDetail: () => void;
  onApprove: () => void;
}

/**
 * Antigravity-style review card bound to the persisted DRAFT plan.
 * The left side opens the plan detail tab; approval is an independent action.
 */
export function ChatPlanReviewCard({
  plan,
  approving,
  approveDisabled,
  onOpenDetail,
  onApprove,
}: ChatPlanReviewCardProps) {
  const { t } = useTranslation("pages");
  const summary = plan.summary?.trim();

  return (
    <Card
      size="sm"
      role="region"
      aria-label={t("chat.management.planReview.title")}
      className="mx-1 mb-2 w-[calc(100%-0.5rem)] overflow-hidden py-0 sm:w-[60%] sm:max-w-[60%]"
    >
      <CardContent className="flex flex-wrap items-stretch gap-2 p-0 sm:flex-nowrap">
        <button
          type="button"
          onClick={onOpenDetail}
          className="flex min-w-0 flex-1 items-start gap-3 rounded-lg px-3 py-2.5 text-left outline-none transition hover:bg-[var(--color-hover-surface)]/60 focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)]"
        >
          <span
            aria-hidden="true"
            className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-primary/10 text-primary"
          >
            <ClipboardList className="size-5" />
          </span>
          <span className="min-w-0 flex-1 space-y-1">
            <span className="flex min-w-0 flex-wrap items-center gap-1.5">
              <span
                title={plan.title}
                className="min-w-0 break-words text-sm font-semibold leading-snug text-[var(--color-on-surface)]"
              >
                {plan.title}
              </span>
              <Badge variant="secondary" className="h-4 shrink-0 rounded px-1.5 text-[10px]">
                v{plan.revision}
              </Badge>
            </span>
            {summary ? (
              <span className="line-clamp-3 block break-words text-xs leading-relaxed text-[var(--color-on-surface-variant)]">
                {summary}
              </span>
            ) : null}
          </span>
        </button>
        <div className="flex shrink-0 items-center px-2 pb-2 sm:px-0 sm:pb-0 sm:pr-2.5">
          <Button
            type="button"
            className="h-9 gap-2 rounded-lg px-4 font-medium [--tron-button-radius:0.625rem]"
            onClick={(event) => {
              event.stopPropagation();
              onApprove();
            }}
            disabled={approving || approveDisabled}
            aria-busy={approving}
          >
            {approving
              ? <LoaderCircle aria-hidden="true" className="size-4 motion-safe:animate-spin" />
              : <Play aria-hidden="true" className="size-3.5 fill-current" />}
            {approving ? t("chat.management.planReview.approving") : t("chat.management.planReview.approve")}
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
