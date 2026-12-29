import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Bot, Package, Puzzle, ShieldCheck } from "lucide-react";
import { Link, useParams, useSearchParams } from "react-router";
import { useTranslation } from "react-i18next";

import { Badge, type BadgeProps } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { MarkdownContent } from "@/components/markdown-content/MarkdownContent";
import {
  getCapabilityPermissionLabel,
  isConsentGatedPermission,
  updateCapabilityPackGrants,
  useCapabilityCatalog,
  useCapabilityUiReady,
  type CapabilitySlotName,
} from "@/domain/capability-ui";
import { capabilityPagePath, capabilitySettingsPagePath } from "@/domain/capability-pages/paths";
import { resolveCapabilitySurfaceRenderer } from "@/domain/capability-pages/surfaceRenderers";
import { localizeCapabilitySurfaceTitle } from "@/domain/settings/constants/settingsNavigation";
import { capabilityDescription, capabilityPackDetails } from "../model/capabilityDescription";
import { PageHeader, SurfaceCard } from "@/shared";
import {
  getCapabilityPack,
  getCapabilityPackPermissions,
  getCapabilityPackReadme,
  readOAuth2Providers,
  updateCapabilityPackPermissions,
  type CapabilityPackPermissionsSnapshot,
  type CapabilityPackRecord,
} from "../api/capabilityApi";
import {
  readPackRelations,
  type CapabilityPackDependencyStatus,
} from "../api/capabilityCenterApi";
import { CapabilityPackSettingsPanel } from "../components/CapabilityPackSettingsPanel";
import { CapabilityOAuthProvidersSection } from "../components/CapabilityOAuthProvidersSection";
import { SkillAgentGrants } from "@/domain/skill/components/SkillAgentGrants";
import {
  CAPABILITY_RESOURCES_CHANGED,
  fetchRegistrySkills,
  notifyCapabilityResourcesChanged,
} from "@/domain/skill/api";
import type { RegistrySkillRecord } from "@/domain/skill/model";

const CONTENT_KIND_ORDER = [
  "Tool", "Skill", "Resource", "Page", "Navigation", "Mcp", "Runtime", "Context", "Policy",
  "Extension", "Implementation", "Plugin", "Dependency", "Permission",
] as const;

const NAVIGATION_KINDS = new Set(["NavigationDomain", "NavigationMenu", "NavigationLayout"]);

const EXTERNAL_ACCOUNTS_HREF = "/settings/external-accounts";

const DEPENDENCY_BADGE_VARIANT: Record<
  CapabilityPackDependencyStatus,
  NonNullable<BadgeProps["variant"]>
> = {
  installed: "outline",
  missing: "error",
  incompatible: "warning",
};

function isDependencyStatus(
  status: string
): status is CapabilityPackDependencyStatus {
  return status in DEPENDENCY_BADGE_VARIANT;
}

function packHref(packId: string) {
  return `/settings/capability-packs/${encodeURIComponent(packId)}`;
}

function discoverPackHref(packId: string) {
  const params = new URLSearchParams({ keyword: packId, focus: packId });
  return `/settings/capability-packs?${params.toString()}`;
}

const LINK_ROW_CLASS =
  "flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 py-2 text-sm underline-offset-2 hover:underline focus-visible:rounded-sm focus-visible:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";

interface RoutableSlotLink {
  href: (packId: string, surfaceId: string) => string;
  actionKey: string;
}

/**
 * Slots that own a standalone route, with their route builder and the label of
 * the "open" action. Non-routable slots (widgets, tabs, chat actions, ...) are
 * simply absent, so adding a routed slot is one table entry instead of another
 * `surface.slot === ...` branch in the surface list.
 */
const ROUTABLE_SLOT_LINKS: Partial<Record<CapabilitySlotName, RoutableSlotLink>> = {
  page: { href: capabilityPagePath, actionKey: "capability:actions.openPack" },
  "settings.page": { href: capabilitySettingsPagePath, actionKey: "capability:actions.openSettings" },
};

function localizedCapabilityText(
  value: string | Record<string, string> | undefined,
  locale: string | undefined,
): string {
  if (!value) return "";
  if (typeof value === "string") return value;
  return localizeCapabilitySurfaceTitle(value, locale);
}

export function CapabilityPackDetailPage() {
  const { packId } = useParams<{ packId: string }>();
  const [searchParams, setSearchParams] = useSearchParams();
  const backParams = new URLSearchParams(searchParams);
  backParams.delete("tab");
  backParams.delete("assignSkills");
  const backSearch = backParams.toString();
  const backHref = backSearch
    ? `/settings/capability-packs?${backSearch}`
    : "/settings/capability-packs";
  const { t, i18n } = useTranslation(["shell", "pages"]);
  const [record, setRecord] = useState<CapabilityPackRecord>();
  const [readmeOverride, setReadmeOverride] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string>();
  const [skills, setSkills] = useState<RegistrySkillRecord[]>([]);
  const [skillsLoading, setSkillsLoading] = useState(false);
  const [skillsError, setSkillsError] = useState<string>();
  const [skillsReloadToken, setSkillsReloadToken] = useState(0);
  const [assignTargets, setAssignTargets] = useState<RegistrySkillRecord[] | null>(null);
  const capabilityCatalog = useCapabilityCatalog();
  const capabilityCatalogReady = useCapabilityUiReady();
  const catalogPack = useMemo(
    () => capabilityCatalog.packs.find((pack) => pack.packId === record?.id),
    [capabilityCatalog.packs, record?.id],
  );
  const [permissions, setPermissions] = useState<CapabilityPackPermissionsSnapshot>();
  const [permissionsLoading, setPermissionsLoading] = useState(false);
  const [permissionsError, setPermissionsError] = useState<string>();
  const [permissionSaving, setPermissionSaving] = useState<string | null>(null);
  const [permissionsReloadToken, setPermissionsReloadToken] = useState(0);
  const activePackId = useRef(packId);
  activePackId.current = packId;
  const deepLinkHandled = useRef(false);
  const pageT = (key: string, options?: Record<string, unknown>) =>
    t(`pages:capabilityManagement.${key}`, options);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setError(undefined);
    setRecord(undefined);
    setReadmeOverride(null);
    setSkills([]);
    setSkillsError(undefined);
    setAssignTargets(null);
    deepLinkHandled.current = false;
    getCapabilityPack(packId ?? "", controller.signal).then((record) => {
      if (!controller.signal.aborted) setRecord(record);
    }).catch((reason: unknown) => {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
    }).finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [packId, i18n.resolvedLanguage]);

  useEffect(() => {
    const controller = new AbortController();
    setSkillsLoading(true);
    fetchRegistrySkills({}, controller.signal).then((items) => {
      if (controller.signal.aborted) return;
      setSkills(items);
      setSkillsError(undefined);
    }).catch((reason: unknown) => {
      if (controller.signal.aborted) return;
      setSkillsError(reason instanceof Error ? reason.message : String(reason));
    }).finally(() => {
      if (!controller.signal.aborted) setSkillsLoading(false);
    });
    return () => controller.abort();
  }, [packId, i18n.resolvedLanguage, skillsReloadToken]);

  useEffect(() => {
    const requestedPackId = record?.id;
    if (!requestedPackId || !capabilityCatalogReady) {
      setPermissions(undefined);
      setPermissionsError(undefined);
      setPermissionsLoading(false);
      return;
    }
    // Only active packs that declare `tron/surfaces.json` are present in the
    // surface catalogue; the permissions endpoint 404s for every other pack.
    if (!catalogPack) {
      setPermissions(undefined);
      setPermissionsError(undefined);
      setPermissionsLoading(false);
      return;
    }
    const controller = new AbortController();
    setPermissionsLoading(true);
    setPermissionsError(undefined);
    getCapabilityPackPermissions(requestedPackId, controller.signal)
      .then((next) => {
        if (!controller.signal.aborted) setPermissions(next);
      })
      .catch((reason: unknown) => {
        if (controller.signal.aborted) return;
        setPermissionsError(reason instanceof Error ? reason.message : String(reason));
      })
      .finally(() => {
        if (!controller.signal.aborted) setPermissionsLoading(false);
      });
    return () => controller.abort();
  }, [record?.id, capabilityCatalogReady, catalogPack, permissionsReloadToken]);

  const handlePermissionToggle = useCallback(async (permission: string, granted: boolean) => {
    const requestedPackId = record?.id;
    if (!requestedPackId) return;
    setPermissionSaving(permission);
    setPermissionsError(undefined);
    try {
      const next = await updateCapabilityPackPermissions(requestedPackId, { [permission]: granted });
      // Update the shared catalogue grants before the slower catalog refresh so
      // capability pages/consent prompts cannot observe a stale grant window.
      updateCapabilityPackGrants(
        requestedPackId,
        next.grants.filter((item) => item.granted).map((item) => item.permission),
      );
      if (activePackId.current !== requestedPackId) return;
      setPermissions(next);
      // Refresh the host catalog so capability pages and consent prompts see the new grant.
      notifyCapabilityResourcesChanged();
    } catch (reason: unknown) {
      if (activePackId.current !== requestedPackId) return;
      setPermissionsError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      if (activePackId.current === requestedPackId) setPermissionSaving(null);
    }
  }, [record?.id]);

  const handleSaved = useCallback(() => {
    const requestedPackId = packId ?? "";
    if (!requestedPackId) return;
    setError(undefined);
    getCapabilityPack(requestedPackId).then((next) => {
      if (activePackId.current !== requestedPackId) return;
      if (next) setRecord(next);
    }).catch((reason: unknown) => {
      if (activePackId.current !== requestedPackId) return;
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  }, [packId]);

  // Capability/skill mutations elsewhere (queue completion, skill page grants)
  // publish this event; keep the derived unassigned state in sync with them.
  useEffect(() => {
    const changed = () => {
      handleSaved();
      setSkillsReloadToken((value) => value + 1);
    };
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
    return () => window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
  }, [handleSaved]);

  const oauth2Providers = useMemo(() => readOAuth2Providers(record), [record]);
  const packSkills = useMemo(
    () => (record ? skills.filter((skill) => skill.providerPackId === record.id) : []),
    [record, skills]
  );
  const availablePackSkills = useMemo(
    () => packSkills.filter((skill) => skill.available),
    [packSkills]
  );
  // Contract C's `unassignedSkillCount` mirrors this list (active pack,
  // available skill, zero enabled grants); deriving it from the registry rows
  // keeps the banner, per-skill badges and dialog targets in agreement.
  const unassignedSkills = useMemo(
    () => availablePackSkills.filter((skill) => skill.assignedAgentCount === 0),
    [availablePackSkills]
  );
  const skillByName = useMemo(
    () => new Map(packSkills.map((skill) => [skill.skillName, skill])),
    [packSkills]
  );

  // `?assignSkills=1` deep link (capability queue notifications): open the
  // grouped grant dialog once the pack skill list is known, then drop only
  // that parameter while leaving `tab` and any other query untouched.
  useEffect(() => {
    if (searchParams.get("assignSkills") !== "1") {
      deepLinkHandled.current = false;
      return;
    }
    if (loading || !record || record.id !== packId || skillsLoading || skillsError) return;
    if (!deepLinkHandled.current) {
      deepLinkHandled.current = true;
      const targets = unassignedSkills.length > 0 ? unassignedSkills : availablePackSkills;
      if (targets.length > 0) setAssignTargets(targets);
    }
    setSearchParams((previous) => {
      const next = new URLSearchParams(previous);
      next.delete("assignSkills");
      return next;
    }, { replace: true, preventScrollReset: true });
  }, [
    searchParams,
    setSearchParams,
    loading,
    record,
    packId,
    skillsLoading,
    skillsError,
    unassignedSkills,
    availablePackSkills,
  ]);

  const handleGrantsSaved = useCallback(() => {
    setAssignTargets(null);
    notifyCapabilityResourcesChanged();
  }, []);

  const groups = new Map<string, NonNullable<CapabilityPackRecord["contents"]>>();
  for (const item of record?.contents ?? []) {
    // OAuth providers are rendered by the dedicated scopes section below with
    // their complete name / description / ID catalog, so skip the summary rows.
    if (item.kind === "OAuthProvider") continue;
    const kind = NAVIGATION_KINDS.has(item.kind) ? "Navigation" : item.kind;
    const group = groups.get(kind) ?? [];
    group.push(item);
    groups.set(kind, group);
  }
  const kinds = [
    ...CONTENT_KIND_ORDER,
    ...Array.from(groups.keys()).filter((kind) => !CONTENT_KIND_ORDER.some((known) => known === kind)).sort(),
  ];
  const contentGroups = kinds.map((kind) => ({ kind, items: groups.get(kind) ?? [] })).filter(({ items }) => items.length > 0);
  const defaultKind = contentGroups.find(({ items }) => items.length > 0)?.kind ?? CONTENT_KIND_ORDER[0];
  const readme = (readmeOverride ?? record?.readme)?.trim();
  const declaredPermissions = (permissions?.declared ?? catalogPack?.permissions ?? [])
    .filter(isConsentGatedPermission);
  const grantedPermissions = new Set<string>(
    permissions
      ? permissions.grants.filter((grant) => grant.granted).map((grant) => grant.permission)
      : catalogPack?.grants ?? [],
  );
  const catalogSurfaces = catalogPack?.surfaces ?? [];
  const catalogAgents = catalogPack?.agents ?? [];
  const locale = i18n.language;
  const handleRelativeReadmeClick = useCallback(
    async (fileName: string) => {
      if (!packId) return;
      try {
        const next = await getCapabilityPackReadme(packId, fileName);
        if (activePackId.current === packId) {
          setReadmeOverride(next.content);
        }
      } catch {
        // Keep the current README if the sibling file is not bundled in the pack.
      }
    },
    [packId]
  );
  const configurable = record?.configurable === true;
  // Relation fields are optional on the wire; absent lists read as empty.
  const { dependencies, dependents, externalAccounts } = readPackRelations(record);
  const hasRelations = dependencies.length > 0 || dependents.length > 0;
  const availableTabs = [
    ...(readme ? ["readme"] : []),
    ...(configurable ? ["settings"] : []),
    ...contentGroups.map(({ kind }) => kind),
  ];
  const requestedTab = searchParams.get("tab");
  const defaultTab = readme ? "readme" : defaultKind;
  const selectedTab = requestedTab && availableTabs.includes(requestedTab) ? requestedTab : defaultTab;

  const handleTabChange = (value: unknown) => {
    if (typeof value !== "string") return;
    setSearchParams((previous) => {
      const next = new URLSearchParams(previous);
      next.set("tab", value);
      return next;
    }, { replace: true, preventScrollReset: true });
  };

  const reloadSkills = () => setSkillsReloadToken((value) => value + 1);

  return <div data-theme-part="capability-pack-detail-page" className="flex flex-col gap-4">
    <PageHeader className="mb-0" title={record?.name ?? pageT("details")} breadcrumbs={[
      { label: t("shell:settings.items.capabilityPacks"), href: backHref },
      { label: record?.name ?? pageT("details") },
    ]} />
    {loading && !record ? <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">{pageT("loading")}</p> : null}
    {error && !record ? <SurfaceCard role="alert" className="text-sm text-[var(--color-error)]">{pageT("loadFailed")}: {error}</SurfaceCard> : null}
    {!loading && !error && !record ? <SurfaceCard>{pageT("notFound")}</SurfaceCard> : null}
    {record ? <div className="flex min-w-0 flex-col gap-4">
      {record.effective && unassignedSkills.length > 0 ? <div
        role="status"
        data-theme-part="capability-pack-unassigned-skills"
        className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-[var(--color-warning)]/25 bg-[var(--color-warning-container,var(--color-surface-container))] px-4 py-3 text-sm text-[var(--color-on-warning-container,var(--color-on-surface))]"
      >
        <div className="min-w-0">
          <p className="font-medium">{pageT("unassignedSkills.title")}</p>
          <p className="mt-0.5 text-xs leading-5">{pageT("unassignedSkills.description", { count: unassignedSkills.length })}</p>
        </div>
        <Button size="sm" onClick={() => setAssignTargets(unassignedSkills)}>{pageT("unassignedSkills.assignNow")}</Button>
      </div> : null}
      {error ? <SurfaceCard role="alert" className="text-sm text-[var(--color-error)]">{pageT("loadFailed")}: {error}</SurfaceCard> : null}
      <SurfaceCard className="space-y-3 p-4">
        <div className="flex items-start gap-3"><Package size={24} className="shrink-0" /><div className="min-w-0 flex-1"><h1 className="text-lg font-semibold">{record.name}</h1><p className="mt-1 break-all font-mono text-xs text-[var(--color-on-surface-variant)]">{record.id}</p></div><div className="flex shrink-0 flex-wrap items-center gap-1.5">{record.lifecycle === "system" ? <Badge variant="info">{t("pages:capabilityCenter.lifecycle.system")}</Badge> : record.lifecycle === "builtin" ? <Badge variant="secondary" className="border-border">{t("pages:capabilityCenter.lifecycle.builtin")}</Badge> : null}<Badge variant={record.effective ? "success" : "outline"}>{pageT(record.effective ? "effective" : "inactive")}</Badge></div></div>
        <MarkdownContent className="max-w-4xl text-sm leading-6 text-[var(--color-on-surface-variant)]" content={capabilityPackDetails(t, record.id, record.description)} />
        <dl className={`grid grid-cols-1 gap-3 border-t border-[var(--color-outline-variant)] pt-3 text-sm ${record.id.startsWith("tron.computer-use") ? "sm:grid-cols-2 xl:grid-cols-4" : "sm:grid-cols-3"}`}>
          <div><dt className="text-[var(--color-on-surface-variant)]">{pageT("packVersion")}</dt><dd className="mt-1 break-words font-medium">{record.version}</dd></div>
          {record.id.startsWith("tron.computer-use") && <div><dt className="text-[var(--color-on-surface-variant)]">{pageT("cuaDriverSdkVersion")}</dt><dd className="mt-1 break-words font-medium">{record.cuaDriverSdkVersion ?? pageT("versionUndeclared")}</dd></div>}
          {([["provider", record.provider], ["updatedAt", record.updatedAt ?? "—"]] as const).map(([key, value]) => <div key={key}><dt className="text-[var(--color-on-surface-variant)]">{pageT(key)}</dt><dd className="mt-1 break-words font-medium">{value}</dd></div>)}
        </dl>
        {externalAccounts.length > 0 && <div className="flex flex-wrap items-start justify-between gap-3 border-t border-[var(--color-outline-variant)] pt-3">
          <div className="min-w-0">
            <h2 className="text-sm font-medium">{pageT("externalAccounts")}</h2>
            <ul className="mt-2 space-y-2">
              {externalAccounts.map((account, index) => <li key={`${account.accountKind}-${index}`} className="min-w-0 text-sm">
                <div className="flex flex-wrap items-center gap-2"><span className="break-words">{account.accountKind}</span><Badge variant="outline">{pageT(account.required ? "externalAccountRequired" : "externalAccountOptional")}</Badge></div>
                {account.scopes.length > 0 && <p className="mt-1 break-all font-mono text-xs leading-5 text-[var(--color-on-surface-variant)]">{pageT("externalAccountScopes")}: {account.scopes.join(", ")}</p>}
              </li>)}
            </ul>
          </div>
          <Button variant="outline" size="sm" nativeButton={false} render={<Link to={EXTERNAL_ACCOUNTS_HREF} />}>{pageT("goAuthorize")}</Button>
        </div>}
      </SurfaceCard>
      {record.lastError ? <SurfaceCard role="alert" className="border-[var(--color-error)]/30 bg-[var(--color-error-container)] text-sm text-[var(--color-on-error-container)]">
        <p className="font-medium">{pageT("lastErrorTitle")}</p>
        <p className="mt-1 whitespace-pre-wrap break-words">{record.lastError}</p>
      </SurfaceCard> : null}
      <CapabilityOAuthProvidersSection providers={oauth2Providers} />
      <div className="grid gap-4 lg:grid-cols-2">
        <SurfaceCard className="min-w-0 p-4" aria-labelledby="capability-pack-surfaces">
          <h2 id="capability-pack-surfaces" className="flex items-center gap-2 text-sm font-medium">
            <Puzzle size={15} aria-hidden="true" />
            {t("capability:packDetail.surfacesTitle")}
          </h2>
          {catalogSurfaces.length > 0 ? (
            <ul className="mt-2 space-y-2">
              {[...catalogSurfaces]
                .sort((left, right) => (left.order ?? 100) - (right.order ?? 100))
                .map((surface) => {
                  const surfaceTitle = localizeCapabilitySurfaceTitle(surface.title, locale) || surface.id;
                  const mode = surface.mode ?? "native";
                  const renderer = resolveCapabilitySurfaceRenderer(surface.mode);
                  const routeLink = ROUTABLE_SLOT_LINKS[surface.slot];
                  return (
                    <li
                      key={surface.id}
                      className="flex flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-[var(--color-outline-variant)] px-3 py-2 text-sm"
                    >
                      <span className="min-w-0 flex-1 basis-40 break-words font-medium">{surfaceTitle}</span>
                      <span className="font-mono text-xs text-[var(--color-on-surface-variant)]">{surface.id}</span>
                      <Badge variant="outline">{t("capability:packDetail.surfaceSlot", { slot: surface.slot })}</Badge>
                      <Badge variant={renderer.badgeVariant}>
                        {t(renderer.labelKey, { mode })}
                      </Badge>
                      {routeLink ? (
                        <Link
                          className="text-xs font-medium underline-offset-2 hover:underline focus-visible:rounded-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                          to={routeLink.href(record.id, surface.id)}
                        >
                          {t(routeLink.actionKey)}
                        </Link>
                      ) : null}
                    </li>
                  );
                })}
            </ul>
          ) : (
            <p className="mt-2 text-sm text-[var(--color-on-surface-variant)]">
              {!capabilityCatalogReady || capabilityCatalog.loading ? t("capability:loading") : t("capability:packDetail.surfacesEmpty")}
            </p>
          )}
        </SurfaceCard>
        <SurfaceCard className="min-w-0 p-4" aria-labelledby="capability-pack-agents">
          <h2 id="capability-pack-agents" className="flex items-center gap-2 text-sm font-medium">
            <Bot size={15} aria-hidden="true" />
            {t("capability:packDetail.agentsTitle")}
          </h2>
          {catalogAgents.length > 0 ? (
            <ul className="mt-2 space-y-2">
              {catalogAgents.map((agent) => {
                const agentName = localizedCapabilityText(agent.name, locale) || agent.code;
                const agentDescription = localizedCapabilityText(agent.description, locale);
                return (
                  <li key={agent.code} className="min-w-0 rounded-md border border-[var(--color-outline-variant)] px-3 py-2 text-sm">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="min-w-0 break-words font-medium">{agentName}</span>
                      <span className="break-all font-mono text-xs text-[var(--color-on-surface-variant)]">{agent.code}</span>
                      {agent.groupName ? <Badge variant="outline">{agent.groupName}</Badge> : null}
                    </div>
                    {agentDescription ? (
                      <p className="mt-1 whitespace-pre-wrap break-words text-xs text-[var(--color-on-surface-variant)]">{agentDescription}</p>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          ) : (
            <p className="mt-2 text-sm text-[var(--color-on-surface-variant)]">
              {!capabilityCatalogReady || capabilityCatalog.loading ? t("capability:loading") : t("capability:packDetail.agentsEmpty")}
            </p>
          )}
        </SurfaceCard>
      </div>
      <SurfaceCard className="min-w-0 p-4" aria-labelledby="capability-pack-permissions">
        <h2 id="capability-pack-permissions" className="flex items-center gap-2 text-sm font-medium">
          <ShieldCheck size={15} aria-hidden="true" />
          {t("capability:packDetail.permissionsTitle")}
        </h2>
        {declaredPermissions.length > 0 ? (
          <>
            <p className="mt-1 text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {t("capability:packDetail.permissionsDescription")}
            </p>
            <ul className="mt-2 divide-y divide-[var(--color-outline-variant)]">
              {declaredPermissions.map((permission) => {
                const granted = grantedPermissions.has(permission);
                const permissionLabel = getCapabilityPermissionLabel(permission, locale);
                return (
                  <li key={permission} className="flex items-center justify-between gap-3 py-2">
                    <div className="min-w-0">
                      <p className="break-all text-sm">{permissionLabel}</p>
                      <p className="mt-0.5 break-all font-mono text-xs text-[var(--color-on-surface-variant)]">{permission}</p>
                    </div>
                    <Switch
                      aria-label={permissionLabel}
                      checked={granted}
                      disabled={permissionSaving !== null}
                      onCheckedChange={(checked) => { void handlePermissionToggle(permission, checked); }}
                    />
                  </li>
                );
              })}
            </ul>
          </>
        ) : (
          <p className="mt-2 text-sm text-[var(--color-on-surface-variant)]">
            {!capabilityCatalogReady || permissionsLoading ? t("capability:loading") : t("capability:packDetail.permissionsEmpty")}
          </p>
        )}
        {permissionsError ? (
          <div role="alert" className="mt-2 flex flex-wrap items-center gap-2 text-xs text-[var(--color-error)]">
            <span>{t("capability:permission.failed")}: {permissionsError}</span>
            <Button size="sm" variant="outline" onClick={() => setPermissionsReloadToken((value) => value + 1)}>
              {t("capability:retry")}
            </Button>
          </div>
        ) : null}
      </SurfaceCard>
      {hasRelations && <div className="grid gap-4 lg:grid-cols-2">
        {dependencies.length > 0 && <SurfaceCard className="min-w-0 p-4" aria-labelledby="capability-pack-dependencies">
          <h2 id="capability-pack-dependencies" className="text-sm font-medium">{pageT("dependencies")}</h2>
          <ul className="mt-1 divide-y divide-[var(--color-outline-variant)]">
            {dependencies.map((dependency) => {
              const isMissing =
                dependency.status === "missing" || !dependency.installedVersion;
              return (
                <li key={dependency.packId} className="min-w-0">
                  <Link
                    to={
                      isMissing
                        ? discoverPackHref(dependency.packId)
                        : packHref(dependency.packId)
                    }
                    className={LINK_ROW_CLASS}
                  >
                    <span className="min-w-0 flex-1 basis-40 break-words font-medium">{dependency.name || dependency.packId}</span>
                    <span className="font-mono text-xs text-[var(--color-on-surface-variant)]">{dependency.requiredVersion ?? "—"}{dependency.installedVersion ? ` · ${pageT("installedVersion")} ${dependency.installedVersion}` : ""}</span>
                    {isDependencyStatus(dependency.status) ? <Badge variant={DEPENDENCY_BADGE_VARIANT[dependency.status]}>{pageT(`dependencyStatus.${dependency.status}`)}</Badge> : <Badge variant="outline">{dependency.status}</Badge>}
                  </Link>
                </li>
              );
            })}
          </ul>
        </SurfaceCard>}
        {dependents.length > 0 && <SurfaceCard className="min-w-0 p-4" aria-labelledby="capability-pack-dependents">
          <h2 id="capability-pack-dependents" className="text-sm font-medium">{pageT("dependents")}</h2>
          <ul className="mt-1 divide-y divide-[var(--color-outline-variant)]">
            {dependents.map((dependent) => <li key={dependent.packId} className="min-w-0">
              <Link to={packHref(dependent.packId)} className={LINK_ROW_CLASS}>
                <span className="min-w-0 flex-1 basis-40 break-words font-medium">{dependent.name || dependent.packId}</span>
                <Badge variant={dependent.enabled === true ? "success" : "outline"}>{pageT(dependent.enabled === true ? "effective" : "inactive")}</Badge>
              </Link>
            </li>)}
          </ul>
        </SurfaceCard>}
      </div>}
      <Tabs key={record.id} value={selectedTab} onValueChange={handleTabChange} className="min-w-0">
        <TabsList aria-label={pageT("contents")} className="max-w-full flex-wrap justify-start gap-1 box-border! group-data-horizontal/tabs:h-auto">
          {readme && <TabsTrigger value="readme" className="flex-none px-2 2xl:px-3">README</TabsTrigger>}
          {configurable && <TabsTrigger value="settings" className="flex-none px-2 2xl:px-3">{pageT("settings.tab")}</TabsTrigger>}
          {contentGroups.map(({ kind, items }) => <TabsTrigger key={kind} value={kind} className="flex-none gap-2 px-2 2xl:px-3">
            {t(`pages:capabilityManagement.contentKinds.${kind}`, { defaultValue: kind })}
            <span className="font-mono text-xs text-[var(--color-on-surface-variant)]">{items.length}</span>
          </TabsTrigger>)}
        </TabsList>
        {readme && <TabsContent value="readme">
          <SurfaceCard className="min-w-0 p-4 sm:p-6">
            <MarkdownContent
              ariaLabel="README"
              content={readme}
              untrustedExternal
              onRelativeReadmeClick={handleRelativeReadmeClick}
            />
          </SurfaceCard>
        </TabsContent>}
        {configurable && <TabsContent value="settings">
          <CapabilityPackSettingsPanel packId={record.id} onSaved={handleSaved} />
        </TabsContent>}
        {contentGroups.map(({ kind, items }) => <TabsContent key={kind} value={kind}>
          {items.length === 0 ? <SurfaceCard className="text-sm text-[var(--color-on-surface-variant)]">{pageT("emptyContents")}</SurfaceCard> :
            <div className="space-y-3">
              {kind === "Skill" ? <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="text-xs text-[var(--color-on-surface-variant)]" role={skillsError ? "alert" : undefined}>
                  {skillsError ? `${pageT("skills.loadFailed")}: ${skillsError}` : skillsLoading ? t("pages:agentSkills.loading") : pageT("skills.summary", { total: availablePackSkills.length, count: unassignedSkills.length })}
                </p>
                <div className="flex flex-wrap items-center gap-2">
                  {skillsError ? <Button size="sm" variant="outline" onClick={reloadSkills}>{t("pages:agentSkills.retry")}</Button> : null}
                  {availablePackSkills.length > 1 ? <Button size="sm" variant="outline" disabled={skillsLoading} onClick={() => setAssignTargets(availablePackSkills)}>{pageT("skills.assignAll")}</Button> : null}
                </div>
              </div> : null}
              <ul className="grid gap-3 sm:grid-cols-2">{items.map((item, index) => {
                const skill = kind === "Skill" ? skillByName.get(item.name) : undefined;
                const assignedCount = skill?.assignedAgentCount;
                const showUnassigned = !!skill && skill.available && assignedCount === 0;
                return <li key={`${item.name}-${index}`}>
                  <SurfaceCard className="flex h-full min-w-0 flex-col p-3">
                    {kind === "Navigation" && <Badge variant="outline" className="mb-2">{t(`pages:capabilityManagement.contentKinds.${item.kind}`, { defaultValue: item.kind })}</Badge>}
                    <h2 className="break-words text-sm font-semibold">{item.displayName || item.name}</h2>
                    {item.displayName && item.displayName !== item.name && <p className="mt-1 break-all font-mono text-xs text-[var(--color-on-surface-variant)]">{item.name}</p>}
                    {item.kind !== "Plugin" && (item.kind !== "NavigationLayout" || item.description) ? <p className="mt-2 max-w-4xl whitespace-pre-wrap break-words text-sm text-[var(--color-on-surface-variant)]">{(item.kind === "Tool" ? item.description : capabilityDescription(t, item.kind, item.name, item.description)) || pageT("noDescription")}</p> : null}
                    {item.kind === "NavigationLayout" && !!item.provides?.length && <ul className="mt-2 space-y-1 text-xs text-[var(--color-on-surface-variant)]">{item.provides.map((menuCode, index) => <li key={`${menuCode}-${index}`} className="break-all font-mono">{menuCode}</li>)}</ul>}
                    {kind === "Skill" ? <div className="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-[var(--color-outline-variant)] pt-2">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Badge variant="outline">{assignedCount === undefined ? "—" : pageT("skills.assignedCount", { count: assignedCount })}</Badge>
                        {showUnassigned ? <Badge variant="warning">{pageT("skills.unassigned")}</Badge> : null}
                      </div>
                      <Button size="sm" variant="outline" disabled={!skill || !skill.available || skillsLoading} onClick={() => { if (skill) setAssignTargets([skill]); }}>{pageT("skills.assign")}</Button>
                    </div> : null}
                  </SurfaceCard>
                </li>;
              })}</ul>
            </div>}
        </TabsContent>)}
      </Tabs>
    </div> : null}
    {assignTargets && assignTargets.length > 0 ? <SkillAgentGrants
      skills={assignTargets}
      onClose={() => setAssignTargets(null)}
      onSaved={handleGrantsSaved}
    /> : null}
  </div>;
}
