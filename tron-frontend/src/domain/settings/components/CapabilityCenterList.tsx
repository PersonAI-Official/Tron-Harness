import { useEffect, useRef } from "react";
import { BadgeCheck, Folder, Globe, LoaderCircle, Star } from "lucide-react";
import { Link, useLocation } from "react-router";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { cn } from "@/shared/lib/utils";
import { useLocaleFormatters } from "@/shared/hooks/useLocaleFormatters";
import { capabilityDescription } from "../model/capabilityDescription";
import { formatCapabilityTierLabel } from "../model/platformLabels";
import type { CenterPack } from "../api/capabilityCenterApi";
import { readUnassignedSkillCount } from "../api/capabilityApi";
import type { CapabilityQueueItem } from "../api/capabilityQueueApi";

interface Props {
  records: CenterPack[];
  busy: boolean;
  queuedItems?: Map<string, CapabilityQueueItem>;
  highlightedPackId?: string;
  installingPackIds?: ReadonlySet<string>;
  onDetail: (pack: CenterPack) => void;
  onInstall: (pack: CenterPack) => void;
  onToggle: (pack: CenterPack) => void;
  onRemove: (pack: CenterPack) => void;
}

const SOURCE_CARD_STYLE: Record<
  CenterPack["source"],
  {
    stripe: string;
    metaIcon: string;
  }
> = {
  official: {
    stripe: "border-l-[3px] border-l-[#4F46E5]",
    metaIcon: "text-[#4F46E5]",
  },
  local: {
    stripe: "border-l-[3px] border-l-[#0D9488]",
    metaIcon: "text-[#0D9488]",
  },
  third_party: {
    stripe: "border-l-[3px] border-l-[#D97706]",
    metaIcon: "text-[#D97706]",
  },
};

function renderSourceMetaIcon(source: CenterPack["source"], className: string) {
  if (source === "local") {
    return (
      <Folder
        size={13}
        aria-hidden="true"
        className={cn("shrink-0", className)}
      />
    );
  }
  if (source === "third_party") {
    return (
      <Globe
        size={13}
        aria-hidden="true"
        className={cn("shrink-0", className)}
      />
    );
  }
  return (
    <BadgeCheck
      size={13}
      aria-hidden="true"
      className={cn("shrink-0", className)}
    />
  );
}
export function CapabilityCenterList({
  records,
  busy,
  queuedItems,
  highlightedPackId,
  installingPackIds,
  onDetail,
  onInstall,
  onToggle,
  onRemove,
}: Props) {
  const { t } = useTranslation("pages");
  const { formatNumber } = useLocaleFormatters();
  const location = useLocation();
  const highlightedRef = useRef<HTMLLIElement | null>(null);
  useEffect(() => {
    if (highlightedPackId && highlightedRef.current) {
      highlightedRef.current.scrollIntoView({
        block: "center",
        behavior: "smooth",
      });
    }
  }, [highlightedPackId, records]);
  const text = (key: string, options?: Record<string, unknown>) =>
    t(`capabilityCenter.${key}`, options);
  const assignSearch = new URLSearchParams(location.search);
  assignSearch.delete("tab");
  assignSearch.set("assignSkills", "1");
  const assignSkillsSearch = assignSearch.toString();
  const tierLabels = {
    universal: text("universal"),
    declarative: text("runtimeTier.declarative"),
    wasm: text("runtimeTier.wasm"),
    native: text("runtimeTier.native"),
    platformCount: (count: number) => t("capabilityCenter.platformCount", { count }),
  };
  return (
    <ul
      className="grid min-w-0 auto-rows-fr grid-cols-[repeat(auto-fill,minmax(min(100%,18rem),1fr))] gap-4"
      aria-label={text("results")}
    >
      {records.map((pack) => {
        const queuedItem = queuedItems?.get(pack.packId);
        const queued = Boolean(queuedItem);
        const installQueued = queuedItem?.operation === "install";
        const installRunning = installQueued && queuedItem.status === "running";
        const installing = Boolean(installingPackIds?.has(pack.packId));
        const archBadge = formatCapabilityTierLabel(pack, tierLabels);
        const unassignedSkillCount = readUnassignedSkillCount(pack);
        const hasActions = Boolean(
          (pack.installedVersion && (pack.canUninstall || pack.canDisable)) ||
            (pack.releaseId && (!pack.installedVersion || pack.updateAvailable))
        );
        const showFooter = pack.stars != null || hasActions;
        const sourceStyle =
          SOURCE_CARD_STYLE[pack.source] ?? SOURCE_CARD_STYLE.official;
        const localizedDescription = capabilityDescription(
          t,
          "Pack",
          pack.packId,
          pack.description
        );
        const descriptionText = pack.builtin
          ? localizedDescription
          : pack.releaseId
            ? localizedDescription
            : localizedDescription.trim() || text("localDescription");
        const isHighlighted = Boolean(
          highlightedPackId && pack.packId === highlightedPackId
        );
        return (
          <li
            key={pack.packId}
            ref={isHighlighted ? highlightedRef : undefined}
            className="min-w-0"
          >
            <Tooltip>
              <TooltipTrigger
                render={
                  <Card
                    data-settings-card
                    data-theme-part="capability-center-card"
                    data-source={pack.source}
                    className={cn(
                      "relative isolate h-full w-full min-w-0 gap-3 p-4",
                      sourceStyle.stripe,
                      isHighlighted &&
                        "ring-2 ring-[var(--color-primary)] ring-offset-2 ring-offset-[var(--color-surface)]"
                    )}
                  />
                }
              >
              {/* A stretched native link/button is a sibling of the actions, never their parent. */}
              {pack.installedVersion ? (
                <Button
                  variant="ghost"
                  className="absolute inset-0 z-0 h-full w-full rounded-[inherit] p-0"
                  aria-label={t("capabilityCenter.viewPack", { name: pack.name })}
                  disabled={busy}
                  nativeButton={false}
                  render={
                    <Link
                      to={{
                        pathname: `/settings/capability-packs/${encodeURIComponent(
                          pack.packId
                        )}`,
                        search: location.search,
                      }}
                    />
                  }
                />
              ) : pack.releaseId ? (
                <Button
                  variant="ghost"
                  className="absolute inset-0 z-0 h-full w-full rounded-[inherit] p-0"
                  aria-label={t("capabilityCenter.viewPack", { name: pack.name })}
                  disabled={busy || installing}
                  onClick={() => onDetail(pack)}
                />
              ) : null}
              <div className="pointer-events-none relative flex min-w-0 items-start gap-3">
                <div className="min-w-0 flex-1 space-y-2">
                  <h2 className="line-clamp-2 min-h-10 break-words text-sm font-semibold leading-5">
                    {pack.name}
                  </h2>
                  <div className="flex h-[3.25rem] content-start flex-wrap items-center gap-1.5 overflow-hidden sm:h-[2.75rem]">
                    {pack.lifecycle === "system" ? (
                      <Badge
                        variant="info"
                        className="border-info-foreground/20 bg-info-foreground/10"
                      >
                        {text("lifecycle.system")}
                      </Badge>
                    ) : pack.lifecycle === "builtin" ? (
                      <Badge variant="secondary" className="border-border">
                        {text("lifecycle.builtin")}
                      </Badge>
                    ) : null}
                    <Badge variant="outline">{archBadge}</Badge>
                    {!pack.compatibleWithCurrentPlatform && (
                      <Badge variant="warning">
                        {text("incompatiblePlatform")}
                      </Badge>
                    )}
                    {pack.enabled && unassignedSkillCount > 0 ? (
                      <Link
                        to={{
                          pathname: `/settings/capability-packs/${encodeURIComponent(
                            pack.packId
                          )}`,
                          search: assignSkillsSearch,
                        }}
                        className="pointer-events-auto relative z-10 inline-flex rounded-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                      >
                        <Badge variant="warning">
                          {text("unassignedSkills", { count: unassignedSkillCount })}
                        </Badge>
                      </Link>
                    ) : null}
                    {pack.updateAvailable ? (
                      <Badge variant="warning">{text("updatable")}</Badge>
                    ) : pack.installedVersion && !pack.enabled ? (
                      <Badge variant="outline">{text("disabled")}</Badge>
                    ) : null}
                    {queued && (
                      <Badge variant="info">
                        {text(
                          queuedItem?.status === "running"
                            ? installQueued
                              ? "queue.installing"
                              : "queue.running"
                            : "queue.queued"
                        )}
                      </Badge>
                    )}
                    {(pack.categories?.length
                      ? pack.categories
                      : pack.category
                        ? [pack.category]
                        : []
                    ).map((cat) => (
                      <Badge key={cat} variant="outline">
                        {t(`capabilityCenter.categoryNames.${cat}`, {
                          defaultValue: cat,
                        })}
                      </Badge>
                    ))}
                  </div>
                </div>
              </div>
              <div className="pointer-events-none relative min-w-0 flex-1 space-y-3">
                <p className="line-clamp-2 min-h-12 break-words text-sm leading-6 text-[var(--color-on-surface-variant)]">
                  {descriptionText}
                </p>
                <p className="truncate font-mono text-xs text-[var(--color-on-surface-variant)]">
                  {pack.packId}
                </p>
                {pack.lastError && (
                  <p
                    className="pointer-events-auto break-words text-xs text-[var(--color-error)]"
                    role="status"
                  >
                    {text("packFailed")}: {pack.lastError}
                  </p>
                )}
                <div className="flex min-w-0 flex-nowrap items-center justify-between gap-x-3 text-xs text-[var(--color-on-surface-variant)]">
                  <span className="inline-flex min-w-0 flex-1 items-center gap-1">
                    {renderSourceMetaIcon(pack.source, sourceStyle.metaIcon)}
                    <span className="truncate">{pack.author}</span>
                  </span>
                  <span className="shrink-0 font-mono tabular-nums">
                    {pack.updateAvailable
                      ? `${pack.installedVersion} → ${pack.version}`
                      : pack.installedVersion ?? pack.version}
                  </span>
                </div>
                {pack.updateCheckFailed && (
                  <p className="text-xs text-[var(--color-warning)]">
                    {text("updateUnknown")}
                  </p>
                )}
              </div>
              {showFooter ? (
                <div className="pointer-events-none relative mt-auto flex flex-nowrap items-center justify-between gap-2 border-t border-[var(--color-outline-variant)] pt-3">
                  {pack.stars != null ? (
                    <span
                      className="inline-flex shrink-0 items-center gap-1 text-xs tabular-nums text-[var(--color-on-surface-variant)]"
                      aria-label={t("capabilityCenter.starsCount", {
                        value: formatNumber(pack.stars),
                      })}
                    >
                      <Star size={13} aria-hidden="true" />
                      {formatNumber(pack.stars)}
                    </span>
                  ) : (
                    <span />
                  )}
                  <div className="flex shrink-0 items-center justify-end gap-2">
                    {pack.installedVersion && (
                      <>
                        {pack.canUninstall && (
                          <Button
                            className="pointer-events-auto border-[var(--color-error)]/40 text-[var(--color-error)]"
                            variant="outline"
                            size="sm"
                            disabled={busy || queued}
                            onClick={() => onRemove(pack)}
                          >
                            {text("uninstall")}
                          </Button>
                        )}
                        {pack.canDisable && (
                          <Button
                            className="pointer-events-auto"
                            variant="outline"
                            size="sm"
                            disabled={busy || queued}
                            onClick={() => onToggle(pack)}
                          >
                            {text(
                              pack.enabled
                                ? "disable"
                                : pack.lastError
                                ? "retryEnable"
                                : "enable"
                            )}
                          </Button>
                        )}
                      </>
                    )}
                    {pack.releaseId &&
                      (!pack.installedVersion || pack.updateAvailable) && (
                        <Button
                          className="pointer-events-auto"
                          size="sm"
                          disabled={busy || queued || installing}
                          onClick={() =>
                            pack.updateAvailable
                              ? onDetail(pack)
                              : onInstall(pack)
                          }
                        >
                          {installing ? (
                            <>
                              <LoaderCircle
                                size={14}
                                aria-hidden="true"
                                className="animate-spin motion-reduce:animate-none"
                              />
                              {text("working")}
                            </>
                          ) : installQueued ? (
                            text(
                              installRunning
                                ? "queue.installing"
                                : "queue.queued"
                            )
                          ) : (
                            text(pack.updateAvailable ? "update" : "install")
                          )}
                        </Button>
                      )}
                  </div>
                </div>
              ) : null}
              </TooltipTrigger>
              {descriptionText ? (
                <TooltipContent side="top" sideOffset={8} className="max-w-sm">
                  {descriptionText}
                </TooltipContent>
              ) : null}
            </Tooltip>
          </li>
        );
      })}
    </ul>
  );
}
