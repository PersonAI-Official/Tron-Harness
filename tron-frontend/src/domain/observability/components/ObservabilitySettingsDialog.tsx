import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { HelpCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { useToast } from "@/components/ui/toast";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { useLocaleFormatters } from "@/shared";
import {
  useObservabilitySettings,
  useUpdateObservabilitySettings,
} from "../hooks/useObservability";
import type { UpdateObservabilitySettingsPayload } from "../model/Trace";

const DEFAULT_SETTINGS: UpdateObservabilitySettingsPayload = {
  tracesEnabled: false,
  metricsEnabled: false,
  traceRetentionDays: 7,
  metricRetentionDays: 3,
  maxTraceRecords: 10_000,
  maxDiskMb: 512,
};

function formatBytes(
  bytes: number,
  formatNumber: ReturnType<typeof useLocaleFormatters>["formatNumber"],
) {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"] as const;
  const unitIndex =
    bytes > 0
      ? Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1)
      : 0;
  const value = bytes / 1024 ** unitIndex;
  return `${formatNumber(value, { maximumFractionDigits: unitIndex === 0 ? 0 : 1 })} ${units[unitIndex]}`;
}

function FieldHintTooltip({ content }: { content: string }) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            type="button"
            aria-label={content}
            onClick={(event) => event.preventDefault()}
            className="inline-flex size-4 shrink-0 items-center justify-center rounded-full text-[var(--color-on-surface-variant)] transition-colors hover:text-[var(--color-on-surface)] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[var(--color-primary)]"
          >
            <HelpCircle aria-hidden="true" className="size-3.5" />
          </button>
        }
      />
      <TooltipContent className="max-w-xs">{content}</TooltipContent>
    </Tooltip>
  );
}

export function ObservabilitySettingsDialog() {
  const { t } = useTranslation("observability");
  const { formatNumber } = useLocaleFormatters();
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const query = useObservabilitySettings(open);
  const save = useUpdateObservabilitySettings();

  const [draft, setDraft] =
    useState<UpdateObservabilitySettingsPayload>(DEFAULT_SETTINGS);

  useEffect(() => {
    if (!open || !query.data) return;
    setDraft({
      tracesEnabled: query.data.tracesEnabled,
      metricsEnabled: query.data.metricsEnabled,
      traceRetentionDays: query.data.traceRetentionDays,
      metricRetentionDays: query.data.metricRetentionDays,
      maxTraceRecords: query.data.maxTraceRecords,
      maxDiskMb: query.data.maxDiskMb,
    });
  }, [open, query.data]);

  const traceRetentionInvalid =
    !Number.isInteger(draft.traceRetentionDays) ||
    draft.traceRetentionDays < 1 ||
    draft.traceRetentionDays > 365;
  const metricRetentionInvalid =
    !Number.isInteger(draft.metricRetentionDays) ||
    draft.metricRetentionDays < 1 ||
    draft.metricRetentionDays > 365;
  const maxTraceRecordsInvalid =
    !Number.isInteger(draft.maxTraceRecords) ||
    draft.maxTraceRecords < 100 ||
    draft.maxTraceRecords > 500_000;
  const maxDiskMbInvalid =
    !Number.isInteger(draft.maxDiskMb) ||
    draft.maxDiskMb < 16 ||
    draft.maxDiskMb > 102_400;

  const invalid =
    traceRetentionInvalid ||
    metricRetentionInvalid ||
    maxTraceRecordsInvalid ||
    maxDiskMbInvalid;

  const updateNumber = (
    field: keyof Omit<
      UpdateObservabilitySettingsPayload,
      "tracesEnabled" | "metricsEnabled"
    >,
    raw: string,
  ) => {
    const parsed = raw.trim() === "" ? 0 : Number(raw);
    setDraft((prev) => ({
      ...prev,
      [field]: Number.isFinite(parsed) ? Math.trunc(parsed) : 0,
    }));
  };

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (invalid || save.isPending) return;
    try {
      await save.mutateAsync(draft);
      toast.success(t("settingsSaved"));
      setOpen(false);
    } catch (error) {
      toast.error(
        error instanceof Error ? error.message : t("settingsSaveFailed"),
      );
    }
  };

  const dbBytes = query.data?.telemetryDbBytes;

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger
        render={
          <Button variant="outline">
            {t("settingsButton")}
          </Button>
        }
      />
      <DialogContent className="gap-5 p-6 sm:max-w-lg">
        <DialogHeader className="pr-8">
          <DialogTitle>{t("settingsTitle")}</DialogTitle>
        </DialogHeader>

        <form
          noValidate
          onSubmit={(event) => void handleSubmit(event)}
          className="space-y-5"
        >
          <section className="space-y-3">
            <h3 className="text-xs font-semibold uppercase tracking-wide text-[var(--color-on-surface-variant)]">
              {t("settingsCollectionTitle")}
            </h3>
            <div className="divide-y divide-[var(--color-outline-variant)] rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container)]">
              <label className="flex cursor-pointer items-center justify-between gap-4 px-4 py-3">
                <div className="flex items-center gap-1.5 text-sm font-medium">
                  <span>{t("settingsTracesLabel")}</span>
                  <FieldHintTooltip content={t("settingsTracesDesc")} />
                </div>
                <Switch
                  checked={draft.tracesEnabled}
                  disabled={query.isLoading || save.isPending}
                  onCheckedChange={(checked) =>
                    setDraft((prev) => ({ ...prev, tracesEnabled: checked }))
                  }
                />
              </label>

              <label className="flex cursor-pointer items-center justify-between gap-4 px-4 py-3">
                <div className="flex items-center gap-1.5 text-sm font-medium">
                  <span>{t("settingsMetricsLabel")}</span>
                  <FieldHintTooltip content={t("settingsMetricsDesc")} />
                </div>
                <Switch
                  checked={draft.metricsEnabled}
                  disabled={query.isLoading || save.isPending}
                  onCheckedChange={(checked) =>
                    setDraft((prev) => ({ ...prev, metricsEnabled: checked }))
                  }
                />
              </label>
            </div>
          </section>

          <section className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-xs font-semibold uppercase tracking-wide text-[var(--color-on-surface-variant)]">
                {t("settingsRetentionTitle")}
              </h3>
              {dbBytes != null && (
                <span className="text-xs tabular-nums text-[var(--color-on-surface-variant)]">
                  {t("settingsCurrentUsage", {
                    size: formatBytes(dbBytes, formatNumber),
                  })}
                </span>
              )}
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <Field invalid={traceRetentionInvalid} className="gap-1.5">
                <FieldLabel className="gap-1.5 text-xs sm:text-xs">
                  <span>{t("settingsTraceRetentionDays")}</span>
                  <FieldHintTooltip content={t("settingsDaysRangeHint")} />
                </FieldLabel>
                <Input
                  type="number"
                  aria-invalid={traceRetentionInvalid}
                  value={draft.traceRetentionDays || ""}
                  disabled={query.isLoading || save.isPending}
                  onChange={(e) =>
                    updateNumber("traceRetentionDays", e.target.value)
                  }
                />
                {traceRetentionInvalid && (
                  <FieldError match>{t("settingsDaysRangeHint")}</FieldError>
                )}
              </Field>

              <Field invalid={metricRetentionInvalid} className="gap-1.5">
                <FieldLabel className="gap-1.5 text-xs sm:text-xs">
                  <span>{t("settingsMetricRetentionDays")}</span>
                  <FieldHintTooltip content={t("settingsDaysRangeHint")} />
                </FieldLabel>
                <Input
                  type="number"
                  aria-invalid={metricRetentionInvalid}
                  value={draft.metricRetentionDays || ""}
                  disabled={query.isLoading || save.isPending}
                  onChange={(e) =>
                    updateNumber("metricRetentionDays", e.target.value)
                  }
                />
                {metricRetentionInvalid && (
                  <FieldError match>{t("settingsDaysRangeHint")}</FieldError>
                )}
              </Field>

              <Field invalid={maxTraceRecordsInvalid} className="gap-1.5">
                <FieldLabel className="gap-1.5 text-xs sm:text-xs">
                  <span>{t("settingsMaxTraceRecords")}</span>
                  <FieldHintTooltip content={t("settingsTraceLimitHint")} />
                </FieldLabel>
                <Input
                  type="number"
                  aria-invalid={maxTraceRecordsInvalid}
                  value={draft.maxTraceRecords || ""}
                  disabled={query.isLoading || save.isPending}
                  onChange={(e) =>
                    updateNumber("maxTraceRecords", e.target.value)
                  }
                />
                {maxTraceRecordsInvalid && (
                  <FieldError match>{t("settingsTraceLimitHint")}</FieldError>
                )}
              </Field>

              <Field invalid={maxDiskMbInvalid} className="gap-1.5">
                <FieldLabel className="gap-1.5 text-xs sm:text-xs">
                  <span>{t("settingsMaxDiskMb")}</span>
                  <FieldHintTooltip content={t("settingsMaxDiskHint")} />
                </FieldLabel>
                <Input
                  type="number"
                  aria-invalid={maxDiskMbInvalid}
                  value={draft.maxDiskMb || ""}
                  disabled={query.isLoading || save.isPending}
                  onChange={(e) => updateNumber("maxDiskMb", e.target.value)}
                />
                {maxDiskMbInvalid && (
                  <FieldError match>{t("settingsMaxDiskHint")}</FieldError>
                )}
              </Field>
            </div>
          </section>

          <DialogFooter className="-mx-6 -mb-6 px-6 py-4">
            <Button
              type="button"
              variant="outline"
              disabled={save.isPending}
              onClick={() => setOpen(false)}
            >
              {t("resetCancel")}
            </Button>
            <Button type="submit" disabled={invalid || query.isLoading || save.isPending}>
              {save.isPending ? t("settingsSaving") : t("settingsSave")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
