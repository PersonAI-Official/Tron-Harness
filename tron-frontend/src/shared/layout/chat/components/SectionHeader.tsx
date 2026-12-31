import { ChevronRight, ChevronsDownUp, ChevronsUpDown, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ShellShortcutAction } from "@/shared/lib/keyboardShortcuts";
import ActionButton from "./ActionButton";
import { cn } from "@/shared/lib/utils";

interface SectionHeaderProps {
  label: string;
  open: boolean;
  onToggle: () => void;
  onCreate: () => void;
  createLabel: string;
  createDisabled?: boolean;
  shortcutAction: ShellShortcutAction;
  allExpanded?: boolean;
  onToggleAll?: () => void;
  toggleAllDisabled?: boolean;
}

const headerActionClassName =
  "size-6 shrink-0 justify-center rounded text-sidebar-foreground/60 transition-opacity hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:outline-2 focus-visible:outline-ring motion-reduce:transition-none [@media(hover:hover)]:opacity-0 group-hover/section:opacity-100 group-has-[:focus-visible]/section:opacity-100 group-hover/section:disabled:opacity-30 group-has-[:focus-visible]/section:disabled:opacity-30 [@media(hover:none)]:disabled:opacity-30";

export function SectionHeader({
  label,
  open,
  onToggle,
  onCreate,
  createLabel,
  createDisabled,
  shortcutAction,
  allExpanded,
  onToggleAll,
  toggleAllDisabled,
}: SectionHeaderProps) {
  const { t } = useTranslation("common");
  const ToggleAllIcon = allExpanded ? ChevronsDownUp : ChevronsUpDown;
  const toggleAllLabel = t(allExpanded ? "actions.collapseAll" : "actions.expandAll");
  return (
    <div className="group/section flex h-7 min-w-0 items-center gap-1 rounded px-2 text-sm font-medium">
      <button
        type="button"
        aria-expanded={open}
        title={t(open ? "actions.collapse" : "actions.expand")}
        onClick={onToggle}
        className="flex h-full min-w-0 flex-1 items-center gap-1 text-left text-sidebar-foreground/50 transition-colors hover:text-sidebar-foreground focus-visible:rounded focus-visible:outline-2 focus-visible:outline-ring"
      >
        <span className="truncate">{label}</span>
        <ChevronRight size={12} className={cn("shrink-0 opacity-60 transition-[opacity,transform] motion-reduce:transition-none [@media(hover:hover)]:opacity-0 group-hover/section:opacity-60 group-has-[:focus-visible]/section:opacity-60", open && "rotate-90")} aria-hidden="true" />
      </button>
      {onToggleAll ? (
        <ActionButton
          aria-label={toggleAllLabel}
          disabled={toggleAllDisabled}
          onClick={onToggleAll}
          className={headerActionClassName}
        >
          <ToggleAllIcon size={14} aria-hidden="true" />
        </ActionButton>
      ) : null}
      <ActionButton
        aria-label={createLabel}
        shortcutAction={shortcutAction}
        disabled={createDisabled}
        onClick={onCreate}
        className={headerActionClassName}
      >
        <Plus size={15} aria-hidden="true" />
      </ActionButton>
    </div>
  );
}
