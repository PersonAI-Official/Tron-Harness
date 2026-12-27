import { useMemo } from "react";
import { useLocation, useParams } from "react-router";
import { useTranslation } from "react-i18next";

import { useTabVisibility } from "@/components/editable-tabs";
import { Button } from "@/components/ui/button";
import {
  useCapabilityCatalog,
  useCapabilityPackSurfaces,
  useCapabilityUiReady,
} from "@/domain/capability-ui";
import { buildCapabilityRouteInfo } from "./paths";
import {
  resolveCapabilitySurfaceRenderer,
  type CapabilityPageSlotName,
} from "./surfaceRenderers";

function useCapabilityRouteInfo() {
  const { pathname, search } = useLocation();
  return useMemo(() => buildCapabilityRouteInfo(pathname, search), [pathname, search]);
}

/**
 * Renders one declared capability surface by route:
 * `/capability-pages/:packId/:surfaceId` for `page` surfaces and
 * `/settings/capability-pages/:packId/:surfaceId` for `settings.page` surfaces.
 * The rendering mode (`surface.mode ?? "native"`) is resolved through the
 * declarative `SURFACE_RENDERERS` registry, so a new mode needs no branch here.
 */
export function CapabilityPage({ slotName = "page" }: { slotName?: CapabilityPageSlotName }) {
  const { packId = "", surfaceId = "" } = useParams<{ packId: string; surfaceId: string }>();
  const { t } = useTranslation("capability");
  const route = useCapabilityRouteInfo();
  const active = useTabVisibility();
  const catalog = useCapabilityCatalog();
  const catalogReady = useCapabilityUiReady();
  const pack = useCapabilityPackSurfaces(packId);

  const surface = pack?.surfaces.find((item) => item.id === surfaceId);

  if (!surface || surface.slot !== slotName) {
    if (!catalogReady || catalog.loading) {
      return (
        <div className="flex h-full min-h-80 flex-col items-center justify-center gap-3 p-6" role="status">
          <p className="text-sm text-[var(--color-on-surface-variant)]">{t("loading")}</p>
        </div>
      );
    }
    return (
      <div role="alert" className="flex h-full min-h-80 flex-col items-start justify-center gap-3 p-6">
        <p className="text-sm text-[var(--color-on-surface)]">
          {catalog.error ? t("loadFailed") : t("notFound")}
        </p>
        <Button type="button" variant="outline" onClick={() => catalog.refresh()}>
          {t("retry")}
        </Button>
      </div>
    );
  }

  const renderer = resolveCapabilitySurfaceRenderer(surface.mode);

  return (
    <div
      className="flex h-full min-h-80 min-w-0 flex-col"
      data-capability-page={slotName}
      data-capability-surface={`${packId}/${surfaceId}`}
    >
      {renderer.render({
        packId,
        surfaceId,
        slotName,
        title: surface.title,
        route,
        active,
      })}
    </div>
  );
}

/** Settings-layout route wrapper for `slot: "settings.page"` surfaces. */
export function CapabilitySettingsPage() {
  return <CapabilityPage slotName="settings.page" />;
}
