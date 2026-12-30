import { useLocaleFormatters } from "@/shared/hooks/useLocaleFormatters";
import { useUserTimeZone } from "@/shared/hooks/useUserTimeZone";

export interface SchedulePreviewResultProps {
  emptyLabel: string;
  error?: string;
  headerLabel: string;
  times: number[] | null;
  timeZone: string;
}

export function SchedulePreviewResult({
  emptyLabel,
  error,
  headerLabel,
  times,
  timeZone,
}: SchedulePreviewResultProps) {
  const { currentLocale } = useLocaleFormatters();
  const { timeZone: userTimeZone } = useUserTimeZone();

  if (error) {
    return <p role="alert" className="mt-2 text-sm text-[var(--color-error)]">{error}</p>;
  }
  if (!times) {
    return null;
  }

  return (
    <div className="mt-2 text-sm text-[var(--color-on-surface-variant)]">
      <p>{headerLabel}</p>
      {times.length ? (
        <ol>
          {times.map((time) => {
            const primary = new Intl.DateTimeFormat(currentLocale, {
              timeZone,
              dateStyle: "medium",
              timeStyle: "medium",
            }).format(new Date(time));
            const secondary = timeZone !== userTimeZone
              ? ` (${userTimeZone}: ${new Intl.DateTimeFormat(currentLocale, {
                timeZone: userTimeZone,
                dateStyle: "medium",
                timeStyle: "medium",
              }).format(new Date(time))})`
              : "";
            return <li key={time}>{primary}{secondary}</li>;
          })}
        </ol>
      ) : (
        <p>{emptyLabel}</p>
      )}
    </div>
  );
}
