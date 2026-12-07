import { Square, Terminal } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useToast } from "@/components/ui/toast";
import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";

export interface BackgroundCommandItem {
  taskId: string;
  command: string;
  cwd?: string | null;
  pid: number;
  ageMs: number;
  tty: boolean;
}

export const BACKGROUND_COMMAND_MIN_AGE_MS = 10_000;

export function filterBackgroundCommands(items: BackgroundCommandItem[]): BackgroundCommandItem[] {
  return items.filter((item) => item.ageMs >= BACKGROUND_COMMAND_MIN_AGE_MS);
}

export function backgroundCommandsEndpoint(sessionCode: string, taskId?: string) {
  return `/api/v1/chats/sessions/${encodeURIComponent(sessionCode)}/commands${taskId ? `/${encodeURIComponent(taskId)}/stop` : ""}`;
}

function formatSingleLineCommand(command: string): string {
  return command.replace(/\s+/g, " ").trim();
}

export function ChatBackgroundCommandsControl({
  sessionCode,
  runActive,
}: {
  sessionCode?: string | null;
  runActive: boolean;
}) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const [items, setItems] = useState<BackgroundCommandItem[]>([]);
  const [stoppingIds, setStoppingIds] = useState<Record<string, boolean>>({});
  const apiEnabled = getServiceDataSource("chat") === "api";

  const fetchCommands = useCallback(
    async (signal?: AbortSignal) => {
      if (!sessionCode || !apiEnabled) {
        setItems([]);
        return [] as BackgroundCommandItem[];
      }
      const raw = await requestApi<BackgroundCommandItem[]>(
        backgroundCommandsEndpoint(sessionCode),
        { signal },
      );
      const next = filterBackgroundCommands(raw);
      if (!signal?.aborted) {
        setItems(next);
        if (next.length === 0) setOpen(false);
      }
      return next;
    },
    [apiEnabled, sessionCode],
  );

  useEffect(() => {
    if (!sessionCode || !apiEnabled) {
      setItems([]);
      setOpen(false);
      return;
    }
    let cancelled = false;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const activeWatch = runActive || open || items.length > 0;

    async function poll() {
      try {
        const next = await fetchCommands(controller.signal);
        if (!cancelled && (runActive || open || next.length > 0)) {
          timer = setTimeout(() => {
            void poll();
          }, 2000);
        }
      } catch {
        if (!cancelled && activeWatch) {
          timer = setTimeout(() => {
            void poll();
          }, 3000);
        }
      }
    }

    void poll();
    return () => {
      cancelled = true;
      controller.abort();
      if (timer) clearTimeout(timer);
    };
  }, [apiEnabled, fetchCommands, items.length, open, runActive, sessionCode]);

  async function handleStop(taskId: string) {
    if (!sessionCode || stoppingIds[taskId]) return;
    setStoppingIds((current) => ({ ...current, [taskId]: true }));
    try {
      await requestApi(`POST ${backgroundCommandsEndpoint(sessionCode, taskId)}`);
      await fetchCommands();
    } catch (reason) {
      toast.error(
        reason instanceof Error
          ? reason.message
          : t("chat.management.backgroundCommands.stopFailed"),
      );
    } finally {
      setStoppingIds((current) => {
        const next = { ...current };
        delete next[taskId];
        return next;
      });
    }
  }

  if (!sessionCode || !apiEnabled || items.length === 0) {
    return null;
  }

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="h-8 shrink-0 gap-1.5 rounded-md px-2 text-xs text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] data-popup-open:bg-[var(--color-hover-surface)] data-popup-open:text-[var(--color-on-surface)]"
            aria-label={t("chat.management.backgroundCommands.triggerAria", {
              count: items.length,
            })}
          />
        }
      >
        <span className="relative flex size-2 shrink-0" aria-hidden="true">
          <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-500 opacity-75" />
          <span className="relative inline-flex size-2 rounded-full bg-emerald-500" />
        </span>
        <Terminal className="size-3.5 shrink-0" aria-hidden="true" />
        <span>
          {t("chat.management.backgroundCommands.badge", {
            count: items.length,
          })}
        </span>
      </PopoverTrigger>
      <PopoverContent
        side="top"
        align="start"
        sideOffset={8}
        className="w-[360px] max-w-[calc(100vw-2rem)] p-2"
      >
        <div className="mb-1.5 flex items-center justify-between px-1 text-xs font-medium text-[var(--color-on-surface)]">
          <span>
            {t("chat.management.backgroundCommands.title", {
              count: items.length,
            })}
          </span>
        </div>
        <div className="flex max-h-64 flex-col gap-1.5 overflow-y-auto">
          {items.map((item) => {
            const stopping = Boolean(stoppingIds[item.taskId]);
            const displayCommand = formatSingleLineCommand(item.command);
            return (
              <div
                key={item.taskId}
                className="flex items-center justify-between gap-2 rounded-lg border border-border/60 bg-background/50 px-2.5 py-1.5 text-xs"
              >
                <span
                  className="w-[252px] min-w-0 flex-1 truncate font-mono text-[11px] font-medium text-[var(--color-on-surface)]"
                  title={item.command}
                >
                  {displayCommand}
                </span>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={stopping}
                  onClick={() => {
                    void handleStop(item.taskId);
                  }}
                  className="h-6 shrink-0 gap-1 rounded-md px-2 text-[11px] text-destructive hover:bg-destructive/10 hover:text-destructive"
                >
                  <Square className="size-3 fill-current" aria-hidden="true" />
                  <span>
                    {stopping
                      ? t("chat.management.backgroundCommands.stopping")
                      : t("chat.management.backgroundCommands.stop")}
                  </span>
                </Button>
              </div>
            );
          })}
        </div>
      </PopoverContent>
    </Popover>
  );
}
