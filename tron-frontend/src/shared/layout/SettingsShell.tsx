import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  ArrowLeft,
  ChevronDown,
  ChevronRight,
  Search,
  type LucideIcon,
  Settings2,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Link,
  useLocation,
  useNavigate,
} from "react-router";

import { cn } from "@/shared/lib/utils";
import { useBackgroundOccluder } from "@/shared/theme/backgroundOccluder";
import "./settingsLayout.css";
import { buttonVariants } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  settingHighlightParam,
  useSettingHighlight,
} from "@/domain/settings/hooks/useSettingHighlight";
import {
  searchSettings,
  type SettingsSearchResult,
} from "@/domain/settings/lib/settingsSearch";
import { useTabStore, type TabItem } from "@/store/tabStore";

interface SettingsNavItem {
  href: string;
  icon?: LucideIcon;
  label: string;
  translationKey: string;
  keywords?: readonly string[];
}

interface SettingsNavGroup {
  groupKey: string;
  items: readonly SettingsNavItem[];
  label: string;
  translationKey: string;
}

interface SettingsShellProps {
  activeItem: string;
  children: ReactNode;
  contentClassName?: string;
  items: readonly SettingsNavGroup[];
}

const settingsReturnToStorageKey = "tron.settings.returnTo";

function hrefPathname(href: string): string {
  try {
    return new URL(href, "https://tron.local").pathname;
  } catch {
    return href;
  }
}

function normalizePathname(pathname: string): string {
  if (pathname.length <= 1) return pathname;
  return pathname.replace(/\/+$/, "") || "/";
}

// Escape first closes the topmost overlay. Settings pages mount dialogs,
// menus, selectors, and fullscreen viewers, so leave those keys to the layer.
const escapeLayerSelector = [
  "[aria-modal='true']",
  "[data-slot='dialog-content']",
  "[data-slot='sheet-content']",
  "[data-slot='popover-content']",
  "[data-slot='dropdown-menu-content']",
  "[data-slot='dropdown-menu-sub-content']",
  "[data-slot='context-menu-content']",
  "[data-slot='select-positioner']",
  "[data-slot='combobox-positioner']",
  "[data-slot='tooltip-content']",
  "[role='dialog']",
  "[role='alertdialog']",
  "[role='menu']",
  "[role='listbox']",
].join(", ");

function hasOpenEscapeLayer() {
  if (typeof document === "undefined") return false;
  if (document.body.style.overflow === "hidden") return true;
  return document.querySelector(escapeLayerSelector) !== null;
}

function resolveReturnTo(state: unknown, tabs: TabItem[], activeTabId: string | null) {
  // Closing the last tab retains its URL; returning to it would reopen that tab.
  if (!tabs.some((tab) => !tab.hide)) return "/workspace";

  const availablePath = (path: string) => {
    const target = new URL(path, "https://tron.local");
    const sessionCode = target.pathname === "/chats" ? target.searchParams.get("sessionCode") : null;
    if (!sessionCode || tabs.some((tab) => {
      const url = new URL(tab.path, "https://tron.local");
      return url.pathname === "/chats" && url.searchParams.get("sessionCode") === sessionCode;
    })) return path;
    return tabs.find((tab) => tab.id === activeTabId && !tab.hide)?.path
      ?? tabs.find((tab) => !tab.hide)?.path ?? "/workspace";
  };

  if (state && typeof state === "object" && "from" in state && typeof state.from === "string" && state.from.length > 0) {
    return availablePath(state.from);
  }

  if (typeof window !== "undefined") {
    const storedReturnTo = window.sessionStorage.getItem(settingsReturnToStorageKey);
    if (storedReturnTo) {
      return availablePath(storedReturnTo);
    }
  }

  return "/assistants";
}

export function SettingsShell({ activeItem, children, contentClassName, items }: SettingsShellProps) {
  const { t, i18n } = useTranslation(["common", "shell", "pages", "observability", "capability"]);
  const location = useLocation();
  const navigate = useNavigate();
  useSettingHighlight();
  const tabs = useTabStore((state) => state.tabs);
  const activeTabId = useTabStore((state) => state.activeTabId);
  const returnTo = resolveReturnTo(location.state, tabs, activeTabId);
  const visibleItems = useMemo(() => items, [items]);
  const flatItems = useMemo(() => visibleItems.flatMap((group) => group.items), [visibleItems]);
  // Capability settings pages can share the same localized title (two packs may
  // both have "Dashboard"), so highlight strictly by the current pathname.
  // Static detail routes (e.g. /settings/capability-packs/:id) still fall back
  // to the legacy label match via `activeItem`.
  const currentPathname = normalizePathname(location.pathname);
  const selectedHrefItems = useMemo(() => {
    const matched = new Set<SettingsNavItem>();
    for (const item of flatItems) {
      if (normalizePathname(hrefPathname(item.href)) === currentPathname) {
        matched.add(item);
      }
    }
    return matched;
  }, [currentPathname, flatItems]);
  const hasExactHrefMatch = selectedHrefItems.size > 0;
  const isNavItemSelected = (item: SettingsNavItem) =>
    hasExactHrefMatch ? selectedHrefItems.has(item) : item.label === activeItem;
  const [searchQuery, setSearchQuery] = useState("");
  const [activeResultIndex, setActiveResultIndex] = useState(0);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const surfaceRef = useRef<HTMLElement>(null);
  useBackgroundOccluder(surfaceRef);
  const [collapsedGroups, setCollapsedGroups] = useState<Record<string, boolean>>(() => (
    Object.fromEntries(visibleItems.map((group) => [group.groupKey, false]))
  ));
  const mobileActiveItemRef = useRef<HTMLAnchorElement | null>(null);
  const activeGroupKey = useMemo(() => {
    const hrefMatch = visibleItems.find((group) => group.items.some((item) => selectedHrefItems.has(item)));
    if (hrefMatch) return hrefMatch.groupKey;
    return visibleItems.find((group) => group.items.some((item) => item.label === activeItem))?.groupKey ?? null;
  }, [activeItem, selectedHrefItems, visibleItems]);
  const previousActiveGroupKeyRef = useRef(activeGroupKey);

  const trimmedQuery = searchQuery.trim();
  const isSearching = trimmedQuery.length > 0;
  const searchResults = useMemo(
    () => (isSearching ? searchSettings(trimmedQuery, visibleItems, t, i18n) : { pages: [], settings: [] }),
    [i18n, isSearching, t, trimmedQuery, visibleItems],
  );
  const flatSearchResults = useMemo<SettingsSearchResult[]>(
    () => [...searchResults.pages, ...searchResults.settings],
    [searchResults.pages, searchResults.settings],
  );

  useEffect(() => {
    setActiveResultIndex(0);
  }, [trimmedQuery]);

  useEffect(() => {
    if (typeof window !== "undefined" && returnTo !== "/assistants") {
      window.sessionStorage.setItem(settingsReturnToStorageKey, returnTo);
    }
  }, [returnTo]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) {
        return;
      }

      // Cmd/Ctrl+K or '/' (when not typing in a field) focuses the settings search input.
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k" && !event.altKey) {
        if (hasOpenEscapeLayer()) return;
        event.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
        return;
      }

      if (
        event.key === "/"
        && !event.metaKey
        && !event.ctrlKey
        && !event.altKey
        && !(event.target instanceof HTMLElement && (
          event.target.isContentEditable
          || ["INPUT", "TEXTAREA", "SELECT"].includes(event.target.tagName)
        ))
      ) {
        if (hasOpenEscapeLayer()) return;
        event.preventDefault();
        searchInputRef.current?.focus();
        return;
      }

      if (event.key !== "Escape" || event.repeat) {
        return;
      }
      if (hasOpenEscapeLayer()) return;

      if (searchQuery.length > 0) {
        event.preventDefault();
        setSearchQuery("");
        return;
      }

      if (document.activeElement === searchInputRef.current) {
        event.preventDefault();
        searchInputRef.current?.blur();
        return;
      }

      navigate(returnTo);
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [navigate, returnTo, searchQuery]);

  useEffect(() => {
    if (previousActiveGroupKeyRef.current === activeGroupKey) return;
    previousActiveGroupKeyRef.current = activeGroupKey;
    if (!activeGroupKey) return;
    setCollapsedGroups((current) => (
      current[activeGroupKey] ? { ...current, [activeGroupKey]: false } : current
    ));
  }, [activeGroupKey]);

  useEffect(() => {
    const frame = window.requestAnimationFrame(() => {
      mobileActiveItemRef.current?.scrollIntoView({
        behavior: "auto",
        block: "nearest",
        inline: "center",
      });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [activeItem, currentPathname]);

  function toggleGroup(groupKey: string) {
    setCollapsedGroups((current) => ({ ...current, [groupKey]: !current[groupKey] }));
  }

  function navItemLabel(item: SettingsNavItem) {
    return item.translationKey ? t(item.translationKey) : item.label;
  }

  function navGroupLabel(group: SettingsNavGroup) {
    return group.translationKey ? t(group.translationKey) : group.label;
  }

  function buildResultTarget(result: SettingsSearchResult): string {
    if (!result.settingId) return result.href;
    const params = new URLSearchParams();
    params.set(settingHighlightParam, result.settingId);
    return `${result.href}?${params.toString()}`;
  }

  function openSearchResult(result: SettingsSearchResult) {
    setSearchQuery("");
    navigate(buildResultTarget(result), { state: { from: returnTo } });
  }

  function handleSearchInputKeyDown(event: React.KeyboardEvent<HTMLInputElement>) {
    if (!isSearching || flatSearchResults.length === 0) return;

    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActiveResultIndex((current) => (current + 1) % flatSearchResults.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActiveResultIndex((current) => (current - 1 + flatSearchResults.length) % flatSearchResults.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const target = flatSearchResults[activeResultIndex] ?? flatSearchResults[0];
      if (target) {
        openSearchResult(target);
      }
    }
  }

  return (
    <div data-tron-settings-shell data-theme-anchor="app-shell" className="tron-skin-canvas tron-settings-frame">
      <header className="relative z-30 h-[var(--tron-shell-toolbar-height)] shrink-0 pl-4 pr-[max(1rem,var(--tron-shell-right-gap))] sm:pl-6">
        <div className="flex h-full items-center justify-between gap-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-[var(--color-surface-container)] text-[var(--color-primary)]">
              <Settings2 size={18} aria-hidden="true" />
            </div>
            <div className="min-w-0">
              <p className="truncate text-base font-semibold">{t("shell:settings.title")}</p>
            </div>
          </div>
          <Link
            to={returnTo}
            className={cn(
              buttonVariants({ variant: "ghost" }),
              "h-8 gap-2 px-3 text-sm [--tron-button-radius:0.5rem] [--tron-button-font-weight:500] [--tron-button-ghost-fg:var(--color-on-surface-variant)] [--tron-button-ghost-hover-fg:var(--color-on-surface)] motion-reduce:transition-none",
            )}
          >
            <ArrowLeft className="size-4" aria-hidden="true" />
            {t("shell:settings.backToApp")}
          </Link>
        </div>
      </header>

      <div className="tron-settings-body">
        <aside data-theme-anchor="sidebar" className="tron-settings-navigation mt-3 min-h-0 min-w-0 px-4 pb-4 lg:px-2 lg:overflow-y-auto lg:overscroll-y-contain">
          <div className="relative mb-3 pt-0.5">
            <Search
              size={15}
              aria-hidden="true"
              className="pointer-events-none absolute left-3 top-[calc(50%+1px)] -translate-y-1/2 text-[var(--color-on-surface-variant)]"
            />
            <Input
              ref={searchInputRef}
              type="text"
              role="combobox"
              aria-expanded={isSearching}
              aria-controls="settings-search-results"
              aria-label={t("shell:settings.searchPlaceholder")}
              placeholder={t("shell:settings.searchPlaceholder")}
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              onKeyDown={handleSearchInputKeyDown}
              className="h-9 rounded-full border-[var(--color-outline-variant)] bg-[var(--color-surface-container)] pl-9 pr-8 text-sm shadow-none transition-[border-color,background-color,box-shadow] placeholder:text-[var(--color-on-surface-variant)] focus-visible:border-[var(--color-primary)]/70 focus-visible:bg-[var(--color-surface)] focus-visible:outline-none focus-visible:ring-0 focus-visible:shadow-[0_0_0_2px_color-mix(in_srgb,var(--color-primary)_16%,transparent)]"
            />
            {searchQuery.length > 0 ? (
              <button
                type="button"
                aria-label={t("shell:settings.clearSearch")}
                onClick={() => {
                  setSearchQuery("");
                  searchInputRef.current?.focus();
                }}
                className="absolute right-2 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded-full text-[var(--color-on-surface-variant)] transition-colors hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)] focus-visible:outline-2 focus-visible:outline-[var(--color-focus-ring)]"
              >
                <X size={13} aria-hidden="true" />
              </button>
            ) : null}
          </div>

          {isSearching ? (
            <div
              id="settings-search-results"
              role="listbox"
              aria-label={t("shell:settings.searchResults")}
              className="space-y-4"
            >
              {flatSearchResults.length === 0 ? (
                <p className="px-2 py-6 text-center text-xs text-[var(--color-on-surface-variant)]">
                  {t("shell:settings.searchEmpty")}
                </p>
              ) : (
                <>
                  {searchResults.pages.length > 0 ? (
                    <section className="space-y-1">
                      <p className="px-2 text-[11px] font-semibold uppercase tracking-[0.05em] text-[var(--color-on-surface-variant)]">
                        {t("shell:settings.searchPagesGroup")}
                      </p>
                      {searchResults.pages.map((result, index) => {
                        const Icon = result.icon ?? Settings2;
                        const highlighted = index === activeResultIndex;
                        return (
                          <button
                            key={result.key}
                            type="button"
                            role="option"
                            aria-selected={highlighted}
                            onMouseEnter={() => setActiveResultIndex(index)}
                            onClick={() => openSearchResult(result)}
                            className={cn(
                              "flex w-full min-w-0 items-center gap-2 rounded-lg px-2 py-2 text-left text-sm transition-colors focus-visible:outline-2 focus-visible:outline-[var(--color-focus-ring)]",
                              highlighted
                                ? "bg-[var(--color-surface-container-high)] font-medium text-[var(--color-on-surface)]"
                                : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]",
                            )}
                          >
                            <Icon size={16} className="shrink-0" aria-hidden="true" />
                            <span className="min-w-0 flex-1">
                              <span className="block truncate">{result.title}</span>
                              <span className="block truncate text-[11px] font-normal text-[var(--color-on-surface-variant)]">
                                {result.subtitle}
                              </span>
                            </span>
                          </button>
                        );
                      })}
                    </section>
                  ) : null}

                  {searchResults.settings.length > 0 ? (
                    <section className="space-y-1">
                      <p className="px-2 text-[11px] font-semibold uppercase tracking-[0.05em] text-[var(--color-on-surface-variant)]">
                        {t("shell:settings.searchItemsGroup")}
                      </p>
                      {searchResults.settings.map((result, offset) => {
                        const index = searchResults.pages.length + offset;
                        const Icon = result.icon ?? SlidersHorizontal;
                        const highlighted = index === activeResultIndex;
                        return (
                          <button
                            key={result.key}
                            type="button"
                            role="option"
                            aria-selected={highlighted}
                            onMouseEnter={() => setActiveResultIndex(index)}
                            onClick={() => openSearchResult(result)}
                            className={cn(
                              "flex w-full min-w-0 items-start gap-2 rounded-lg px-2 py-2 text-left text-sm transition-colors focus-visible:outline-2 focus-visible:outline-[var(--color-focus-ring)]",
                              highlighted
                                ? "bg-[var(--color-surface-container-high)] font-medium text-[var(--color-on-surface)]"
                                : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]",
                            )}
                          >
                            <Icon size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
                            <span className="min-w-0 flex-1">
                              <span className="block truncate">{result.title}</span>
                              <span className="block truncate text-[11px] font-normal text-[var(--color-on-surface-variant)]">
                                {result.subtitle}
                              </span>
                            </span>
                          </button>
                        );
                      })}
                    </section>
                  ) : null}
                </>
              )}
            </div>
          ) : (
            <>
              <nav className="tron-settings-navigation flex gap-[12px] overflow-x-auto lg:hidden" aria-label={t("shell:settings.navigation")}>
                {flatItems.map((item) => {
                  const Icon = item.icon;
                  const selected = isNavItemSelected(item);
                  return (
                    <Link
                      ref={selected ? mobileActiveItemRef : undefined}
                      key={item.href}
                      className={cn(
                        "flex shrink-0 items-center gap-[12px] rounded-lg px-3 py-2 text-sm transition-colors",
                        selected
                          ? "bg-[var(--color-surface-container-high)] font-medium text-[var(--color-on-surface)]"
                          : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]",
                      )}
                      to={item.href}
                      state={{ from: returnTo }}
                      aria-current={selected ? "page" : undefined}
                    >
                      {Icon ? <Icon size={16} className="shrink-0" aria-hidden="true" /> : null}
                      <span className="truncate" title={navItemLabel(item)}>{navItemLabel(item)}</span>
                    </Link>
                  );
                })}
              </nav>
              <div className="mt-3 hidden space-y-4 lg:block">
                {visibleItems.map((group) => {
                  const expanded = !collapsedGroups[group.groupKey];
                  const isActiveGroup = group.groupKey === activeGroupKey;
                  const GroupChevron = expanded ? ChevronDown : ChevronRight;

                  return (
                    <section key={group.groupKey}>
                      <button
                        type="button"
                        className={cn(
                          "group/settings-group flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left transition-colors focus-visible:outline-2 focus-visible:outline-[var(--color-focus-ring)]",
                          isActiveGroup
                            ? "text-[var(--color-on-surface)]"
                            : "text-[var(--color-on-surface-variant)] hover:text-[var(--color-on-surface)]",
                        )}
                        onClick={() => toggleGroup(group.groupKey)}
                        aria-expanded={expanded}
                        aria-controls={`settings-group-${group.groupKey}`}
                      >
                        <span className="text-[11px] font-semibold uppercase tracking-[0.05em]">
                          {navGroupLabel(group)}
                        </span>
                        <GroupChevron size={14} aria-hidden="true" className="shrink-0 transition-opacity motion-reduce:transition-none [@media(hover:hover)]:opacity-0 group-hover/settings-group:opacity-100 group-focus-visible/settings-group:opacity-100" />
                      </button>
                      {expanded ? (
                        <div id={`settings-group-${group.groupKey}`} className="mt-1 space-y-1">
                          {group.items.map((item) => {
                            const Icon = item.icon;
                            const selected = isNavItemSelected(item);

                            return (
                              <Link
                                key={item.href}
                                className={cn(
                                  "flex min-w-0 items-center gap-2 rounded-lg px-2 py-2 text-sm transition-colors",
                                  selected
                                    ? "bg-[var(--color-surface-container-high)] font-medium text-[var(--color-on-surface)]"
                                    : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-surface)] hover:text-[var(--color-on-surface)]",
                                )}
                                to={item.href}
                                state={{ from: returnTo }}
                                aria-current={selected ? "page" : undefined}
                              >
                                {Icon ? <Icon size={16} className="shrink-0" aria-hidden="true" /> : null}
                                <span className="truncate" title={navItemLabel(item)}>{navItemLabel(item)}</span>
                              </Link>
                            );
                          })}
                        </div>
                      ) : null}
                    </section>
                  );
                })}
              </div>
            </>
          )}
        </aside>

        <main
          ref={surfaceRef}
          data-theme-anchor="page"
          data-settings-content
          className={cn(
            "tron-workspace-surface min-w-0 overscroll-y-contain",
            contentClassName ?? "px-4 py-5 sm:px-6",
          )}
        >
          {children}
        </main>
      </div>
    </div>
  );
}
