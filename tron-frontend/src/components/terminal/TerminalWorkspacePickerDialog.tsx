import { Check, Folder } from "lucide-react";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { SessionWorkspace } from "@/domain/chat/model/SessionApplications";
import { cn } from "@/shared/lib/utils";

interface TerminalWorkspacePickerDialogProps {
  open: boolean;
  workspaces: SessionWorkspace[];
  onSelect: (workspace: SessionWorkspace) => void;
  onCancel: () => void;
}

export function TerminalWorkspacePickerDialog({
  open,
  workspaces,
  onSelect,
  onCancel,
}: TerminalWorkspacePickerDialogProps) {
  const { t } = useTranslation("pages");
  const listboxId = useId();
  const listboxRef = useRef<HTMLDivElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);

  useEffect(() => {
    if (!open) return;
    setSelectedIndex(0);
    const frame = window.requestAnimationFrame(() => {
      listboxRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(frame);
  }, [open, workspaces]);

  useEffect(() => {
    if (!open) return;
    optionRefs.current[selectedIndex]?.scrollIntoView({ block: "nearest" });
  }, [open, selectedIndex]);

  function handleNavigationKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (!workspaces.length) return;
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;

    if (event.key === "ArrowDown") {
      event.preventDefault();
      event.stopPropagation();
      setSelectedIndex((current) => (current + 1) % workspaces.length);
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      event.stopPropagation();
      setSelectedIndex((current) => (current - 1 + workspaces.length) % workspaces.length);
      return;
    }
    if (event.key === "Home") {
      event.preventDefault();
      event.stopPropagation();
      setSelectedIndex(0);
      return;
    }
    if (event.key === "End") {
      event.preventDefault();
      event.stopPropagation();
      setSelectedIndex(workspaces.length - 1);
      return;
    }
    if (event.key === "Enter") {
      const target = event.target;
      if (target instanceof HTMLElement && target.closest("[data-workspace-picker-cancel]")) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const chosen = workspaces[selectedIndex] ?? workspaces[0];
      if (chosen) {
        onSelect(chosen);
      }
    }
  }

  const activeOptionId = workspaces[selectedIndex] ? `${listboxId}-option-${selectedIndex}` : undefined;

  return (
    <Dialog open={open} onOpenChange={(nextOpen) => { if (!nextOpen) onCancel(); }}>
      <DialogContent className="sm:max-w-lg" onKeyDown={handleNavigationKeyDown}>
        <DialogHeader>
          <DialogTitle>{t("agentTerminal.workspacePicker.title")}</DialogTitle>
        </DialogHeader>
        <div
          ref={listboxRef}
          id={listboxId}
          role="listbox"
          tabIndex={0}
          aria-label={t("agentTerminal.workspacePicker.title")}
          aria-activedescendant={activeOptionId}
          className="max-h-72 space-y-1 overflow-y-auto rounded-lg border border-[var(--color-outline-variant)] p-1.5 outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)]"
        >
          {workspaces.map((workspace, index) => {
            const selected = index === selectedIndex;
            const optionId = `${listboxId}-option-${index}`;
            return (
              <button
                key={workspace.path}
                ref={(element) => {
                  optionRefs.current[index] = element;
                }}
                id={optionId}
                type="button"
                role="option"
                tabIndex={-1}
                aria-selected={selected}
                onClick={() => onSelect(workspace)}
                className={cn(
                  "flex w-full items-start gap-2.5 rounded-md px-2.5 py-2 text-left transition-colors",
                  selected
                    ? "bg-[var(--color-menu-selected-surface)] text-[var(--color-accent)] ring-1 ring-[var(--color-accent)]/30"
                    : "hover:bg-[var(--color-menu-hover-surface)]",
                )}
              >
                <Folder size={16} className="mt-0.5 shrink-0" aria-hidden="true" />
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-2">
                    <span className="truncate text-sm font-medium text-[var(--color-on-surface)]">{workspace.name}</span>
                    {workspace.isPrimary ? (
                      <span className="shrink-0 rounded bg-[var(--color-surface-container)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--color-on-surface-variant)]">
                        {t("agentTerminal.workspacePicker.primary")}
                      </span>
                    ) : null}
                  </span>
                  <span className="mt-0.5 block break-all font-mono text-xs text-[var(--color-on-surface-variant)]" title={workspace.path}>
                    {workspace.path}
                  </span>
                </span>
                <Check size={16} className={cn("mt-0.5 shrink-0", !selected && "invisible")} aria-hidden="true" />
              </button>
            );
          })}
        </div>
        <DialogFooter className="items-center sm:justify-between">
          <span className="text-xs text-[var(--color-on-surface-variant)]">
            {t("agentTerminal.workspacePicker.hint")}
          </span>
          <Button type="button" variant="outline" data-workspace-picker-cancel="" onClick={onCancel}>
            {t("agentTerminal.workspacePicker.cancel")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
