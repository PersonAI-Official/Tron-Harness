import { useMemo } from "react";

import {
  Combobox,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
} from "@/components/ui/combobox";
import { getSupportedTimeZones } from "@/shared/lib/userTimeZone";

export interface TimeZoneSelectProps {
  ariaLabel: string;
  disabled?: boolean;
  emptyLabel?: string;
  id?: string;
  onChange: (zone: string) => void;
  placeholder?: string;
  value: string;
}

export function TimeZoneSelect({
  ariaLabel,
  disabled = false,
  emptyLabel = "No matching time zone",
  id,
  onChange,
  placeholder,
  value,
}: TimeZoneSelectProps) {
  const zones = useMemo(
    () => getSupportedTimeZones(value ? [value] : []),
    [value],
  );

  return (
    <Combobox
      disabled={disabled}
      items={zones}
      value={value || null}
      onValueChange={(next) => {
        if (typeof next === "string" && next.trim()) {
          onChange(next.trim());
        }
      }}
    >
      <ComboboxInput
        aria-label={ariaLabel}
        autoComplete="off"
        className="h-[var(--tron-input-height,2.25rem)] sm:h-[var(--tron-input-height,2.125rem)]"
        disabled={disabled}
        id={id}
        placeholder={placeholder}
        spellCheck={false}
      />
      <ComboboxPopup className="w-(--anchor-width)">
        <ComboboxEmpty>{emptyLabel}</ComboboxEmpty>
        <ComboboxList>
          {(zone) => (
            <ComboboxItem key={zone} value={zone}>
              {zone}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}
