import { ClipboardList, LoaderCircle, Play } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardTitle } from "@/components/ui/card";

interface ChatPlanReviewCardProps {
  approving: boolean;
  approveDisabled?: boolean;
  onApprove: () => void;
}

/** Review offered after a plan-mode turn produced a plan; approval leaves plan mode. */
export function ChatPlanReviewCard({ approving, approveDisabled, onApprove }: ChatPlanReviewCardProps) {
  const { t } = useTranslation("pages");
  return (
    <Card
      size="sm"
      role="region"
      aria-label={t("chat.management.planReview.title")}
      className="mx-1 mb-2"
    >
      <CardContent className="flex flex-wrap items-center gap-x-4 gap-y-3">
        <div className="flex min-w-0 flex-[1_1_18rem] items-center gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-primary/10 text-primary">
            <ClipboardList aria-hidden="true" className="size-5" />
          </span>
          <div className="min-w-0 space-y-1">
            <CardTitle>{t("chat.management.planReview.title")}</CardTitle>
            <CardDescription>{t("chat.management.planReview.description")}</CardDescription>
          </div>
        </div>
        <Button
          type="button"
          className="ml-auto h-9 gap-2 rounded-lg px-4 font-medium [--tron-button-radius:0.625rem]"
          onClick={onApprove}
          disabled={approving || approveDisabled}
          aria-busy={approving}
        >
          {approving
            ? <LoaderCircle aria-hidden="true" className="size-4 motion-safe:animate-spin" />
            : <Play aria-hidden="true" className="size-3.5 fill-current" />}
          {approving ? t("chat.management.planReview.approving") : t("chat.management.planReview.approve")}
        </Button>
      </CardContent>
    </Card>
  );
}
