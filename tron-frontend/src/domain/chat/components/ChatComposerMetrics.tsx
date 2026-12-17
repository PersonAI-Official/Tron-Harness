import { useQuery } from "@tanstack/react-query";
import type { ChatAdapter } from "@tron/chat-core";
import { Layers, Zap } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { requestApi } from "@/shared/api/httpClient";
import { useProfileStore } from "@/store/profileStore";
import { latestChatComposerMetrics, mergeChatComposerMetrics } from "../model/chatComposerMetrics";
import type { ContextAssemblySnapshot } from "../model/contextAssemblyReport";
import { useChatHistoryUsage } from "../hooks/useChatHistoryUsage";
import "./ChatComposerMetrics.css";

const RING_RADIUS = 5.5;
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

function ContextRingIcon({ percent }: { percent: number }) {
  const clamped = Math.max(0, Math.min(100, percent));
  const offset = RING_CIRCUMFERENCE * (1 - clamped / 100);
  return (
    <svg width={13} height={13} viewBox="0 0 16 16" aria-hidden="true">
      <circle
        cx={8}
        cy={8}
        r={RING_RADIUS}
        fill="none"
        stroke="currentColor"
        strokeOpacity={0.24}
        strokeWidth={2}
      />
      {clamped > 0 && (
        <circle
          cx={8}
          cy={8}
          r={RING_RADIUS}
          fill="none"
          stroke="currentColor"
          strokeWidth={2}
          strokeLinecap="round"
          strokeDasharray={RING_CIRCUMFERENCE}
          strokeDashoffset={offset}
          transform="rotate(-90 8 8)"
        />
      )}
    </svg>
  );
}

export const composerMetricsKey = (sessionCode: string | null) => ["chat-composer-metrics", sessionCode] as const;

interface ChatComposerMetricsProps {
  adapter: ChatAdapter;
  assistantCode?: string | null;
  workspaceCode?: string | null;
  sessionCode: string | null;
  visible: boolean;
  running: boolean;
  onOpen: () => void;
}

export function ChatComposerMetrics({
  adapter, assistantCode, workspaceCode, sessionCode, visible, running, onOpen,
}: ChatComposerMetricsProps) {
  const userCode = useProfileStore((state) => state.session?.user.userCode);
  const metricsRef = useRef<HTMLDivElement>(null);
  const [hidden, setHidden] = useState(false);
  const enabled = visible && !hidden && Boolean(sessionCode);
  // Reloaded sessions have no audit events; the session cache rate comes from
  // the committed steps of `usage-summary`, shared with the context panel's read.
  const history = useChatHistoryUsage(sessionCode ?? "", {
    assistantCode: assistantCode ?? undefined,
    workspaceCode,
    enabled,
    running,
    refreshInterval: running && enabled ? 2_000 : false,
  });
  // Poll inside the indicator so unchanged metrics never re-render the chat.
  // Keep only the aggregate in the cache, not the full session event history.
  const { data: live } = useQuery({
    queryKey: [...composerMetricsKey(sessionCode), userCode, workspaceCode, assistantCode],
    enabled,
    refetchInterval: running && enabled ? 2_000 : false,
    refetchOnWindowFocus: true,
    gcTime: 0,
    retry: false,
    queryFn: async ({ signal }) => {
      if (!sessionCode) return null;
      const [events, context] = await Promise.allSettled([
        adapter.loadAguiEvents(sessionCode),
        requestApi<{ snapshot: ContextAssemblySnapshot | null }>("GET /api/v1/chats/sessions/get-context-assembly", {
          queryParams: { sessionCode },
          headers: assistantCode ? { "X-Assistant-Code": assistantCode } : undefined,
          signal,
        }),
      ]);
      signal.throwIfAborted();
      return latestChatComposerMetrics(
        events.status === "fulfilled" ? events.value : [],
        context.status === "fulfilled" ? context.value.snapshot : null,
      );
    },
  });
  const metrics = useMemo(() => mergeChatComposerMetrics(live ?? null, history.view), [live, history.view]);
  useLayoutEffect(() => {
    const element = metricsRef.current;
    const addon = element?.parentElement;
    const row = addon?.parentElement;
    if (!element || !addon || !row) return;

    const measure = () => {
      const gap = (node: Element) => parseFloat(getComputedStyle(node).columnGap) || 0;
      const siblings = Array.from(addon.children).filter((child) => child !== element && child instanceof HTMLElement && getComputedStyle(child).display !== "none") as HTMLElement[];
      const actions = Array.from(row.children).filter((child) => child !== addon && child instanceof HTMLElement && getComputedStyle(child).display !== "none") as HTMLElement[];
      const required = siblings.reduce((width, child) => width + child.getBoundingClientRect().width, 0)
        + actions.reduce((width, child) => width + child.getBoundingClientRect().width, 0)
        + element.scrollWidth + gap(addon) * siblings.length + gap(row) * actions.length;
      setHidden(required > row.clientWidth);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    observer.observe(element);
    Array.from(addon.children).forEach((child) => observer.observe(child));
    Array.from(row.children).forEach((child) => observer.observe(child));
    measure();
    return () => observer.disconnect();
  }, []);
  const { t, i18n } = useTranslation("pages");
  const number = useMemo(() => new Intl.NumberFormat(i18n.language), [i18n.language]);
  const maximumFractionDigits = metrics?.contextPercent != null && metrics.contextPercent < 10 ? 1 : 0;
  const contextNumber = useMemo(() => new Intl.NumberFormat(i18n.language, { maximumFractionDigits }),
    [i18n.language, maximumFractionDigits]);
  const unavailable = t("chat.composerMetrics.unavailable");
  const speedText = metrics?.tokensPerSecond == null
    ? t("chat.composerMetrics.speedUnavailable")
    : number.format(metrics.tokensPerSecond);
  const speedFull = t("chat.composerMetrics.throughput", { value: speedText });
  const cacheDisplay = t("chat.composerMetrics.cacheHit", {
    value: metrics?.cacheHitPercent == null ? unavailable : number.format(metrics.cacheHitPercent),
  });
  const contextPercent = metrics?.contextPercent ?? null;
  const contextDisplay = t("chat.composerMetrics.context", {
    value: contextPercent == null ? unavailable : contextNumber.format(contextPercent),
  });
  const contextLevel = contextPercent == null
    ? undefined
    : contextPercent >= 90 ? "critical" : contextPercent >= 75 ? "warning" : undefined;
  const contextDetail = contextPercent != null && metrics?.contextUsedTokens != null && metrics.contextWindowTokens != null
    ? t("chat.composerMetrics.contextTitle", {
      used: number.format(metrics.contextUsedTokens),
      limit: number.format(metrics.contextWindowTokens),
      source: metrics.contextEstimated ? t("chat.composerMetrics.estimated") : t("chat.composerMetrics.measured"),
    })
    : t("chat.composerMetrics.contextUnavailableTitle");

  return (
    <div
      ref={metricsRef}
      className="tron-chat-composer-metrics"
      data-hidden={hidden || undefined}
      aria-hidden={hidden || undefined}
      inert={hidden}
      role="group"
      aria-label={t("chat.composerMetrics.ariaLabel")}
    >
      <Tooltip>
        <TooltipTrigger render={
          <button
            className="tron-chat-composer-metrics__item"
            type="button"
            aria-label={`${t("chat.composerMetrics.throughputLabel")} ${speedFull}`}
            onClick={onOpen}
          />
        }>
          <Zap size={13} aria-hidden="true" />
          <span>
            {speedText}
            {metrics?.tokensPerSecond != null && (
              <span className="tron-chat-composer-metrics__unit">{t("chat.composerMetrics.throughputUnit")}</span>
            )}
          </span>
        </TooltipTrigger>
        <TooltipContent side="top" sideOffset={8}>
          <span className="block font-medium">{t("chat.composerMetrics.throughputLabel")} · {speedFull}</span>
          <span className="mt-1 block opacity-85">{t("chat.composerMetrics.throughputTitle")}</span>
        </TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger render={
          <button
            className="tron-chat-composer-metrics__item"
            type="button"
            aria-label={`${t("chat.composerMetrics.cacheHitLabel")} ${cacheDisplay}`}
            onClick={onOpen}
          />
        }>
          <Layers size={13} aria-hidden="true" />
          <span>{cacheDisplay}</span>
        </TooltipTrigger>
        <TooltipContent side="top" sideOffset={8}>
          <span className="block font-medium">{t("chat.composerMetrics.cacheHitLabel")} · {cacheDisplay}</span>
          <span className="mt-1 block opacity-85">{t("chat.composerMetrics.cacheHitTitle")}</span>
        </TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger render={
          <button
            className="tron-chat-composer-metrics__item"
            data-level={contextLevel}
            type="button"
            aria-label={`${t("chat.composerMetrics.contextLabel")} ${contextDisplay}`}
            onClick={onOpen}
          />
        }>
          <ContextRingIcon percent={contextPercent ?? 0} />
          <span>{contextDisplay}</span>
        </TooltipTrigger>
        <TooltipContent side="top" sideOffset={8}>
          <span className="block font-medium">{t("chat.composerMetrics.contextLabel")} · {contextDisplay}</span>
          <span className="mt-1 block opacity-85">{contextDetail}</span>
        </TooltipContent>
      </Tooltip>
    </div>
  );
}
