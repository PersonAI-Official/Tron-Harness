import { Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Field, ToggleSwitch } from "@/components/forms";
import { Button } from "@/components/ui/button";
import { normalizeReasoningEfforts, reasoningEffortOptions } from "@/domain/model/constants/modelPageOptions";
import type { ReasoningEffort } from "@/domain/model/model";
import { cn } from "@/shared/lib/utils";

const commonEfforts: ReasoningEffort[] = ["Low", "Medium", "High"];

export interface ReasoningEffortEditorProps {
  modelNumber: number;
  reasoning: boolean;
  supportedReasoningEfforts: ReasoningEffort[];
  defaultReasoningEffort: ReasoningEffort | null;
  error?: string;
  disabled: boolean;
  canApplyToAll?: boolean;
  onChange: (patch: {
    reasoning?: boolean;
    supportedReasoningEfforts?: ReasoningEffort[];
    defaultReasoningEffort?: ReasoningEffort | null;
  }) => void;
  onApplyToAll?: () => void;
}

export function ReasoningEffortEditor({
  modelNumber,
  reasoning,
  supportedReasoningEfforts,
  defaultReasoningEffort,
  error,
  disabled,
  canApplyToAll = false,
  onChange,
  onApplyToAll,
}: ReasoningEffortEditorProps) {
  const { t } = useTranslation("pages");
  const text = (key: string) => t(`configuredProviders.${key}`);
  const effortLabel = (value: ReasoningEffort) => t(`common:reasoningEffort.values.${value}`);
  const normalizedEfforts = normalizeReasoningEfforts(supportedReasoningEfforts);

  function setEfforts(nextRaw: ReasoningEffort[]) {
    const next = normalizeReasoningEfforts(nextRaw);
    const nextDefault = defaultReasoningEffort && next.includes(defaultReasoningEffort)
      ? defaultReasoningEffort
      : null;
    onChange({
      supportedReasoningEfforts: next,
      defaultReasoningEffort: nextDefault,
    });
  }

  function toggleEffort(value: ReasoningEffort) {
    if (normalizedEfforts.includes(value)) {
      setEfforts(normalizedEfforts.filter((item) => item !== value));
    } else {
      setEfforts([...normalizedEfforts, value]);
    }
  }

  return (
    <div className="space-y-4 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)]/40 p-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <ToggleSwitch
          label={text("models.reasoning")}
          ariaLabel={t("configuredProviders.models.reasoningNumber", { number: modelNumber })}
          checked={reasoning}
          disabled={disabled}
          onCheckedChange={(checked) => onChange({
            reasoning: checked,
            ...(checked ? {} : { supportedReasoningEfforts: [], defaultReasoningEffort: null }),
          })}
        />
        {reasoning && canApplyToAll && onApplyToAll && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={disabled}
            onClick={onApplyToAll}
            className="h-7 px-2 text-xs"
          >
            {text("models.applyReasoningToAll")}
          </Button>
        )}
      </div>

      {reasoning && (
        <div className="space-y-4 border-t border-[var(--color-outline-variant)]/70 pt-4">
          <Field
            label={text("models.reasoningEfforts")}
            hint={text("models.reasoningEffortsHint")}
            hintAriaLabel={text("models.reasoningEfforts")}
            error={error}
            actions={
              <div className="flex items-center gap-1">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={disabled}
                  className="h-6 px-2 text-xs"
                  onClick={() => setEfforts(commonEfforts)}
                >
                  {text("models.effortPresetCommon")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={disabled}
                  className="h-6 px-2 text-xs"
                  onClick={() => setEfforts(reasoningEffortOptions.map((option) => option.value))}
                >
                  {text("discover.selectAll")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={disabled || normalizedEfforts.length === 0}
                  className="h-6 px-2 text-xs"
                  onClick={() => setEfforts([])}
                >
                  {text("discover.clearSelection")}
                </Button>
              </div>
            }
          >
            <div
              role="group"
              aria-label={t("configuredProviders.models.reasoningEffortsNumber", { number: modelNumber })}
              className="grid w-full grid-cols-4 gap-2 sm:grid-cols-8"
            >
              {reasoningEffortOptions.map((option) => {
                const active = normalizedEfforts.includes(option.value);
                return (
                  <button
                    key={option.value}
                    type="button"
                    disabled={disabled}
                    aria-pressed={active}
                    onClick={() => toggleEffort(option.value)}
                    className={cn(
                      "inline-flex h-8 items-center justify-center gap-1 rounded-md border px-2 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50",
                      active
                        ? "border-primary bg-primary/15 text-[var(--color-on-surface)]"
                        : error
                          ? "border-[var(--color-error)] text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)]"
                          : "border-[var(--color-outline-variant)] bg-transparent text-[var(--color-on-surface-variant)] hover:border-[var(--color-outline)] hover:text-[var(--color-on-surface)]",
                    )}
                  >
                    {active && <Check aria-hidden="true" className="size-3 shrink-0" />}
                    <span className="truncate">{effortLabel(option.value)}</span>
                  </button>
                );
              })}
            </div>
          </Field>

          {normalizedEfforts.length > 0 && (
            <Field
              label={text("models.defaultReasoningEffort")}
              hint={text("models.defaultReasoningEffortHint")}
              hintAriaLabel={text("models.defaultReasoningEffort")}
            >
              <div
                role="radiogroup"
                aria-label={t("configuredProviders.models.defaultReasoningEffortNumber", { number: modelNumber })}
                className="flex flex-wrap items-center gap-2"
              >
                <button
                  type="button"
                  role="radio"
                  disabled={disabled}
                  aria-checked={defaultReasoningEffort === null}
                  onClick={() => onChange({ defaultReasoningEffort: null })}
                  className={cn(
                    "inline-flex h-8 items-center justify-center rounded-md border px-3 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50",
                    defaultReasoningEffort === null
                      ? "border-primary bg-primary/15 text-[var(--color-on-surface)]"
                      : "border-[var(--color-outline-variant)] bg-transparent text-[var(--color-on-surface-variant)] hover:border-[var(--color-outline)] hover:text-[var(--color-on-surface)]",
                  )}
                >
                  {t("common:reasoningEffort.chatAutomatic")}
                </button>
                {normalizedEfforts.map((effort) => {
                  const active = defaultReasoningEffort === effort;
                  return (
                    <button
                      key={effort}
                      type="button"
                      role="radio"
                      disabled={disabled}
                      aria-checked={active}
                      onClick={() => onChange({ defaultReasoningEffort: effort })}
                      className={cn(
                        "inline-flex h-8 items-center justify-center rounded-md border px-3 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50",
                        active
                          ? "border-primary bg-primary/15 text-[var(--color-on-surface)]"
                          : "border-[var(--color-outline-variant)] bg-transparent text-[var(--color-on-surface-variant)] hover:border-[var(--color-outline)] hover:text-[var(--color-on-surface)]",
                      )}
                    >
                      {effortLabel(effort)}
                    </button>
                  );
                })}
              </div>
            </Field>
          )}
        </div>
      )}
    </div>
  );
}
