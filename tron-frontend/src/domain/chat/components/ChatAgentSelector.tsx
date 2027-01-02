import { Bot, Check, ChevronDown, Search, X } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/shared/lib/utils";

export interface ChatAgentSelectorOption {
  agentCode: string;
  baseAgentCode?: string | null;
  description?: string;
  kind: "internal" | "system";
  name: string;
}

interface ChatAgentSelectorProps {
  agents: ChatAgentSelectorOption[];
  loading: boolean;
  locked?: boolean;
  onSelect: (agentCode: string) => void;
  selectedAgentCode: string;
}

type AgentGroupKind = ChatAgentSelectorOption["kind"];

const AGENT_GROUP_ORDER: readonly AgentGroupKind[] = ["internal", "system"];

function normalizedFuzzyValue(value: string) {
  return value.trim().toLowerCase().replace(/[\s\-_/.:]+/g, "");
}

function fuzzySubsequenceMatch(query: string, target: string) {
  if (!query) return true;
  let queryIndex = 0;
  for (const char of target) {
    if (char === query[queryIndex]) queryIndex += 1;
    if (queryIndex === query.length) return true;
  }
  return false;
}

function fuzzyTextMatch(query: string, target: string) {
  const rawQuery = query.trim().toLowerCase();
  if (!rawQuery) return true;
  const rawTarget = target.toLowerCase();
  if (rawTarget.includes(rawQuery)) return true;

  const normalizedQuery = normalizedFuzzyValue(query);
  if (!normalizedQuery) return true;
  const normalizedTarget = normalizedFuzzyValue(target);
  if (normalizedTarget.includes(normalizedQuery)) return true;
  return fuzzySubsequenceMatch(normalizedQuery, normalizedTarget);
}

function matchesAgentQuery(
  query: string,
  agent: ChatAgentSelectorOption,
  groupLabel: string,
) {
  const rawQuery = query.trim().toLowerCase();
  if (!rawQuery) return true;
  return (
    fuzzyTextMatch(query, agent.name)
    || fuzzyTextMatch(query, agent.agentCode)
    || (agent.baseAgentCode ? fuzzyTextMatch(query, agent.baseAgentCode) : false)
    || groupLabel.toLowerCase().includes(rawQuery)
  );
}

export function ChatAgentSelector({
  locked,
  loading,
  agents,
  onSelect,
  selectedAgentCode,
}: ChatAgentSelectorProps) {
  const { t } = useTranslation("pages");
  const [open, setOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(-1);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const scrollIntoViewOnActiveRef = useRef(false);
  const listId = useId();

  const selectedAgent = agents.find((agent) => agent.agentCode === selectedAgentCode) ?? null;
  const disabled = loading || agents.length === 0 || Boolean(locked);

  const groupLabels = useMemo<Record<AgentGroupKind, string>>(
    () => ({
      internal: t("chat.management.agentSelector.groups.internal"),
      system: t("chat.management.agentSelector.groups.system"),
    }),
    [t],
  );

  const groupedAgents = useMemo(() => {
    const buckets: Record<AgentGroupKind, ChatAgentSelectorOption[]> = {
      internal: [],
      system: [],
    };
    for (const agent of agents) {
      const label = groupLabels[agent.kind];
      if (!matchesAgentQuery(searchQuery, agent, label)) continue;
      buckets[agent.kind].push(agent);
    }
    return AGENT_GROUP_ORDER
      .map((kind) => ({
        agents: buckets[kind],
        kind,
        label: groupLabels[kind],
      }))
      .filter((group) => group.agents.length > 0);
  }, [agents, groupLabels, searchQuery]);

  const flatAgents = useMemo(
    () => groupedAgents.flatMap((group) => group.agents),
    [groupedAgents],
  );

  const agentIndexMap = useMemo(() => {
    const map = new Map<string, number>();
    flatAgents.forEach((agent, index) => {
      map.set(agent.agentCode, index);
    });
    return map;
  }, [flatAgents]);

  useEffect(() => {
    if (!open) {
      setSearchQuery("");
      setActiveIndex(-1);
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      searchInputRef.current?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    scrollIntoViewOnActiveRef.current = false;
    if (searchQuery.trim() && flatAgents.length > 0) {
      setActiveIndex(0);
    } else {
      setActiveIndex(-1);
    }
  }, [flatAgents.length, open, searchQuery]);

  useEffect(() => {
    if (!scrollIntoViewOnActiveRef.current) return;
    scrollIntoViewOnActiveRef.current = false;
    if (activeIndex < 0) return;
    itemRefs.current[activeIndex]?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  function handleSelect(agentCode: string) {
    onSelect(agentCode);
    setOpen(false);
  }

  return (
    <div className="relative min-w-0">
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger
          aria-label={t("chat.management.agentSelector.selectAria")}
          className="inline-flex h-8 w-full min-w-0 items-center gap-[12px] rounded-md border-0 bg-transparent px-2 text-xs text-[var(--color-on-surface-variant)] shadow-none transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-focus-ring)] disabled:pointer-events-none disabled:opacity-50 data-popup-open:bg-[var(--color-hover-surface)] data-popup-open:text-[var(--color-on-surface)]"
          disabled={disabled}
          title={locked ? t("chat.management.agentSelector.locked") : selectedAgent?.name}
          type="button"
        >
          <Bot aria-hidden="true" className="size-3.5 shrink-0" />
          <span className="truncate">
            {loading
              ? t("chat.management.agentSelector.loading")
              : selectedAgent?.name ?? t("chat.management.agentSelector.mainAgent")}
          </span>
          <ChevronDown aria-hidden="true" className="shrink-0" size={14} />
        </PopoverTrigger>
        <PopoverContent
          align="start"
          aria-label={t("chat.management.agentSelector.selectAria")}
          className="w-64 max-w-[calc(100vw-1rem)] overflow-hidden p-0"
          side="top"
          sideOffset={8}
        >
          <div className="border-b border-[var(--color-outline-variant)] p-1.5">
            <div className="relative">
              <Search
                aria-hidden="true"
                className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-[var(--color-on-surface-variant)]"
              />
              <input
                ref={searchInputRef}
                aria-label={t("chat.management.agentSelector.searchAria")}
                className="h-8 w-full rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-lowest)] pl-7 pr-7 text-xs text-[var(--color-on-surface)] outline-none focus:border-[var(--color-focus-ring)]"
                onChange={(event) => setSearchQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing) return;
                  if (event.key === "ArrowDown") {
                    if (flatAgents.length === 0) return;
                    event.preventDefault();
                    scrollIntoViewOnActiveRef.current = true;
                    setActiveIndex((current) => (current + 1) % flatAgents.length);
                    return;
                  }
                  if (event.key === "ArrowUp") {
                    if (flatAgents.length === 0) return;
                    event.preventDefault();
                    scrollIntoViewOnActiveRef.current = true;
                    setActiveIndex((current) => (
                      current <= 0 ? flatAgents.length - 1 : current - 1
                    ));
                    return;
                  }
                  if (event.key === "Enter") {
                    const target = activeIndex >= 0
                      ? flatAgents[activeIndex]
                      : flatAgents[0];
                    if (!target) return;
                    event.preventDefault();
                    handleSelect(target.agentCode);
                  }
                }}
                placeholder={t("chat.management.agentSelector.searchPlaceholder")}
                type="text"
                value={searchQuery}
              />
              {searchQuery ? (
                <button
                  aria-label={t("chat.management.agentSelector.clearSearch")}
                  className="absolute right-1.5 top-1/2 inline-flex size-5 -translate-y-1/2 items-center justify-center rounded text-[var(--color-on-surface-variant)] transition hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]"
                  onClick={() => {
                    setSearchQuery("");
                    searchInputRef.current?.focus({ preventScroll: true });
                  }}
                  type="button"
                >
                  <X aria-hidden="true" className="size-3.5" />
                </button>
              ) : null}
            </div>
          </div>

          <div className="max-h-72 overflow-y-auto overscroll-contain p-1.5">
            {groupedAgents.length > 0 ? (
              <div
                aria-label={t("chat.management.agentSelector.selectAria")}
                role="listbox"
              >
                {groupedAgents.map((group, groupIndex) => {
                  const groupHeadingId = `${listId}-${group.kind}`;
                  return (
                    <div
                      aria-labelledby={groupHeadingId}
                      className={cn(
                        groupIndex > 0 && "mt-1.5 border-t border-[var(--color-outline-variant)] pt-1.5",
                      )}
                      key={group.kind}
                      role="group"
                    >
                      <p
                        className="px-2.5 pb-1 pt-1 text-[11px] font-semibold text-[var(--color-on-surface-variant)]"
                        id={groupHeadingId}
                      >
                        {group.label}
                      </p>
                      <div className="space-y-0.5">
                        {group.agents.map((agent) => {
                          const flatIndex = agentIndexMap.get(agent.agentCode) ?? -1;
                          const selected = agent.agentCode === selectedAgentCode;
                          const active = flatIndex === activeIndex;
                          return (
                            <button
                              ref={(element) => {
                                if (flatIndex >= 0) {
                                  itemRefs.current[flatIndex] = element;
                                }
                              }}
                              aria-selected={selected}
                              className={cn(
                                "relative flex w-full cursor-pointer flex-col items-start rounded-md px-3 py-2 pr-8 text-left text-sm outline-none transition hover:bg-[var(--color-hover-surface)] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--color-focus-ring)]",
                                active && !selected && "bg-[var(--color-hover-surface)]",
                                selected && "bg-[var(--color-secondary-container)] text-[var(--color-on-secondary-container)]",
                              )}
                              key={agent.agentCode}
                              onClick={() => handleSelect(agent.agentCode)}
                              onMouseEnter={() => setActiveIndex(flatIndex)}
                              role="option"
                              title={agent.description || agent.name}
                              type="button"
                            >
                              {selected ? (
                                <Check aria-hidden="true" className="absolute right-2 top-2.5 size-4" />
                              ) : null}
                              <span className="block w-full min-w-0 truncate font-medium">
                                {agent.name}
                              </span>
                              <span
                                className={cn(
                                  "mt-0.5 block w-full min-w-0 truncate text-[11px]",
                                  selected
                                    ? "text-[var(--color-on-secondary-container)] opacity-80"
                                    : "text-[var(--color-on-surface-variant)]",
                                )}
                              >
                                {agent.agentCode}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </div>
            ) : (
              <p className="px-2.5 py-2 text-xs text-[var(--color-on-surface-variant)]">
                {t("chat.management.agentSelector.noMatch", { query: searchQuery.trim() })}
              </p>
            )}
          </div>
        </PopoverContent>
      </Popover>
    </div>
  );
}
