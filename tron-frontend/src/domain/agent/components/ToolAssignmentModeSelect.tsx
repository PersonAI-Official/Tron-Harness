import { useTranslation } from "react-i18next";
import { SelectInput } from "@/components/forms";
import { SelectItem } from "@/components/ui/select";
import type { ToolAssignmentMode } from "../model";
import { toolAssignmentModeOptions } from "./toolPolicyOptions";

/** One tool-assignment dropdown shared by AgentPolicyFields and AssistantToolPolicyFields. */
export function ToolAssignmentModeSelect({
  value,
  disabled,
  onChange,
  onChooseTools,
}: {
  value: ToolAssignmentMode;
  disabled: boolean;
  onChange: (mode: ToolAssignmentMode) => void;
  onChooseTools?: () => void;
}) {
  const { t } = useTranslation("pages");
  return (
    <SelectInput
      aria-label={t("workspaceAgents.internal.labels.toolAssignmentMode", { defaultValue: "Tool assignment mode" })}
      disabled={disabled}
      value={value}
      onValueChange={(next) => {
        const mode = next as ToolAssignmentMode;
        if (mode === "selected_tools" && onChooseTools) onChooseTools();
        else onChange(mode);
      }}
    >
      {toolAssignmentModeOptions.map((option) => (
        <SelectItem key={option.value} value={option.value}>
          {t(`workspaceAgents.internal.${option.labelKey}`, { defaultValue: option.defaultLabel })}
        </SelectItem>
      ))}
    </SelectInput>
  );
}
