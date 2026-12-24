import { Package, Star } from "lucide-react";
import { Link, useLocation } from "react-router";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useLocaleFormatters } from "@/shared/hooks/useLocaleFormatters";
import { capabilityDescription } from "../model/capabilityDescription";
import { formatCapabilityTierLabel } from "../model/platformLabels";
import type { CenterPack } from "../api/capabilityCenterApi";
import type { CapabilityQueueItem } from "../api/capabilityQueueApi";

interface Props {
  records: CenterPack[];
  busy: boolean;
  queuedItems?: Map<string, CapabilityQueueItem>;
  onDetail: (pack: CenterPack) => void;
  onInstallBuiltin?: (pack: CenterPack) => void;
  onToggle: (pack: CenterPack) => void;
  onRemove: (pack: CenterPack) => void;
}
export function CapabilityCenterList({
  records,
  busy,
  queuedItems,
  onDetail,
  onInstallBuiltin,
  onToggle,
  onRemove,
}: Props) {
  const { t } = useTranslation("pages");
  const { formatNumber } = useLocaleFormatters();
  const location = useLocation();
  const text = (key: string) => t(`capabilityCenter.${key}`);
  const tierLabels = {
    universal: text("universal"),
    declarative: text("runtimeTier.declarative"),
    wasm: text("runtimeTier.wasm"),
    native: text("runtimeTier.native"),
    platformCount: (count: number) => t("capabilityCenter.platformCount", { count }),
  };
  return (
    <ul
      className="grid min-w-0 grid-cols-[repeat(auto-fill,minmax(min(100%,18rem),1fr))] gap-4"
      aria-label={text("results")}
    >
      {records.map((pack) => {
        const queuedItem = queuedItems?.get(pack.packId);
        const queued = Boolean(queuedItem);
        const installQueued = queuedItem?.operation === "install";
        const installRunning = installQueued && queuedItem.status === "running";
        const archBadge = formatCapabilityTierLabel(pack, tierLabels);
        return (
          <li key={pack.packId} className="min-w-0">
            <Card
              data-settings-card
              data-theme-part="capability-center-card"
              className="relative isolate h-full min-w-0 gap-3 p-4"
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
                  disabled={busy}
                  onClick={() => onDetail(pack)}
                />
              ) : null}
              <div className="pointer-events-none relative flex min-w-0 items-start gap-3">
                <Package
                  size={21}
                  aria-hidden="true"
                  className="mt-0.5 shrink-0 text-[var(--color-on-surface-variant)]"
                />
                <div className="min-w-0 flex-1 space-y-2">
                  <h2 className="line-clamp-2 break-words text-sm font-semibold leading-5">
                    {pack.name}
                  </h2>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Badge variant="outline">
                      {text(`sources.${pack.source}`)}
                    </Badge>
                    <Badge variant="outline">{archBadge}</Badge>
                    {!pack.compatibleWithCurrentPlatform && (
                      <Badge variant="warning">
                        {text("incompatiblePlatform")}
                      </Badge>
                    )}
                    {pack.updateAvailable ? (
                      <Badge variant="warning">{text("updatable")}</Badge>
                    ) : pack.installedVersion && !pack.enabled ? (
                      <Badge variant="outline">{text("disabled")}</Badge>
                    ) : null}
                    {queued && (
                      <Badge variant="info">
                        {text(
                          installRunning
                            ? "queue.installing"
                            : "queue.queued"
                        )}
                      </Badge>
                    )}
                    {pack.category && (
                      <Badge variant="outline">
                        {t(`capabilityCenter.categoryNames.${pack.category}`, {
                          defaultValue: pack.category,
                        })}
                      </Badge>
                    )}
                  </div>
                </div>
              </div>
              <div className="pointer-events-none relative min-w-0 flex-1 space-y-3">
                <p className="line-clamp-2 min-h-12 break-words text-sm leading-6 text-[var(--color-on-surface-variant)]">
                  {pack.builtin
                    ? capabilityDescription(
                        t,
                        "Pack",
                        pack.packId,
                        pack.description
                      )
                    : pack.releaseId
                    ? pack.description
                    : pack.description.trim() || text("localDescription")}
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
                <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 text-xs text-[var(--color-on-surface-variant)]">
                  <span className="min-w-0 break-words">{pack.author}</span>
                  <span className="break-all font-mono tabular-nums">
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
              <div className="pointer-events-none relative mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-[var(--color-outline-variant)] pt-3">
                {pack.stars != null ? (
                  <span
                    className="inline-flex items-center gap-1 text-xs tabular-nums text-[var(--color-on-surface-variant)]"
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
                <div className="flex flex-wrap items-center justify-end gap-2">
                  {pack.installedVersion && (
                    <>
                      <Button
                        className="pointer-events-auto border-[var(--color-error)]/40 text-[var(--color-error)]"
                        variant="outline"
                        size="sm"
                        disabled={busy || queued}
                        onClick={() => onRemove(pack)}
                      >
                        {text("uninstall")}
                      </Button>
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
                    </>
                  )}
                  {!pack.installedVersion &&
                    pack.builtin &&
                    !pack.releaseId &&
                    onInstallBuiltin && (
                      <Button
                        className="pointer-events-auto"
                        size="sm"
                        disabled={busy || queued}
                        onClick={() => onInstallBuiltin(pack)}
                      >
                        {installQueued
                          ? text(
                              installRunning
                                ? "queue.installing"
                                : "queue.queued"
                            )
                          : text("install")}
                      </Button>
                    )}
                  {pack.releaseId &&
                    (!pack.installedVersion || pack.updateAvailable) && (
                      <Button
                        className="pointer-events-auto"
                        size="sm"
                        disabled={busy || queued}
                        onClick={() => onDetail(pack)}
                      >
                        {installQueued
                          ? text(
                              installRunning
                                ? "queue.installing"
                                : "queue.queued"
                            )
                          : text(pack.updateAvailable ? "update" : "install")}
                      </Button>
                    )}
                </div>
              </div>
            </Card>
          </li>
        );
      })}
    </ul>
  );
}
