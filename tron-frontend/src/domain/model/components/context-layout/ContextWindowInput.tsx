import { useState } from "react";
import { ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Combobox, ComboboxInput, ComboboxItem, ComboboxList, ComboboxPopup, ComboboxTrigger } from "@/components/ui/combobox";

export interface TokenPreset {
  label: string;
  tokens: number;
}

const defaultWindowPresets: TokenPreset[] = [
  { label: "128K", tokens: 128_000 },
  { label: "500K", tokens: 500_000 },
  { label: "1M", tokens: 1_000_000 },
  { label: "2M", tokens: 2_000_000 },
];

export const outputReservePresets: TokenPreset[] = [
  { label: "0", tokens: 0 },
  { label: "4K", tokens: 4_096 },
  { label: "16K", tokens: 16_384 },
  { label: "32K", tokens: 32_768 },
  { label: "64K", tokens: 65_536 },
];

export function ContextWindowInput({
  value,
  onChange,
  presets = defaultWindowPresets,
  min = 1000,
  max = 100_000_000,
  ariaLabel,
  widthClass = "w-36",
}: {
  value: number;
  onChange: (tokens: number) => void;
  presets?: TokenPreset[];
  min?: number;
  max?: number;
  ariaLabel?: string;
  widthClass?: string;
}) {
  const { t, i18n } = useTranslation("pages");
  const [draft, setDraft] = useState<string | null>(null);
  const number = new Intl.NumberFormat(i18n.language);
  const label = ariaLabel ?? t("contextLayout.previewWindow");

  return <Combobox items={presets} value={presets.find(preset => preset.tokens === value) ?? null}
    inputValue={draft ?? String(value)} itemToStringLabel={preset => String(preset.tokens)}
    filter={() => true}
    onInputValueChange={(text, details) => {
      if (details.reason !== "input-change") return;
      setDraft(text);
      const digits = text.replace(/[\s,]/g, "");
      const tokens = /^\d+$/.test(digits) ? Number(digits) : NaN;
      if (Number.isSafeInteger(tokens) && tokens >= min && tokens <= max) onChange(tokens);
    }}
    onValueChange={preset => {
      if (!preset) return;
      setDraft(null);
      onChange(preset.tokens);
    }}>
    <div className={`relative ${widthClass}`}>
      <ComboboxInput type="text" inputMode="numeric" autoComplete="off" showTrigger={false}
        className="h-8 pr-8 text-right tabular-nums" aria-label={label}
        onBlur={() => setDraft(null)} />
      <ComboboxTrigger aria-label={label} className="absolute inset-y-0 right-0 flex w-8 items-center justify-center rounded-r text-[var(--color-on-surface-variant)] outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)]">
        <ChevronDown size={14} aria-hidden="true" />
      </ComboboxTrigger>
    </div>
    <ComboboxPopup className="min-w-52">
      <ComboboxList>{(preset: TokenPreset) => <ComboboxItem key={preset.tokens} value={preset}>
        <div className="flex items-center justify-between gap-6 tabular-nums">
          <span className="font-medium">{preset.label}</span>
          <span className="text-xs text-[var(--color-on-surface-variant)]">{number.format(preset.tokens)}</span>
        </div>
      </ComboboxItem>}</ComboboxList>
    </ComboboxPopup>
  </Combobox>;
}
