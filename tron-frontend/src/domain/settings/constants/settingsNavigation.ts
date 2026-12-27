import {
  Activity, LayoutDashboard, ChartNoAxesCombined, ScrollText,
  Archive,
  BookOpenText,
  Database,
  GitBranch,
  IdCard,
  Palette,
  Bot,
  Boxes,
  KeyRound,
  ListTree,
  ListTodo,
  Keyboard,
  Network,
  PanelTop,
  Package,
  Puzzle,
  MessageSquareText,
  RefreshCw,
  Settings2,
  Sparkles,
  Wrench,
  Puzzle as PuzzleIcon,
  type LucideIcon,
} from "lucide-react";

import { capabilitySettingsPagePath } from "@/domain/capability-pages/paths";
import { getNavigationIcon } from "@/shared/lib/navigationMenuMapper";

export const settingsNavigation = [
  {
    groupKey: "foundation",
    label: "Foundation",
    translationKey: "shell:settings.groups.foundation",
    items: [
      {
        label: "General",
        href: "/settings/general",
        icon: Settings2,
        translationKey: "shell:settings.items.general",
      },
      {
        label: "Appearance",
        href: "/settings/appearance",
        icon: Palette,
        translationKey: "shell:settings.items.appearance",
      },
      {
        label: "Shortcuts",
        href: "/settings/shortcuts",
        icon: Keyboard,
        translationKey: "shell:settings.items.shortcuts",
      },
      {
        label: "Update Sources",
        href: "/settings/update-sources",
        icon: RefreshCw,
        translationKey: "shell:settings.items.updateSources",
      },
    ],
  },
  {
    groupKey: "platform",
    label: "Platform",
    translationKey: "shell:settings.groups.platform",
    items: [
      {
        label: "Model Providers",
        href: "/settings/model-providers",
        icon: Sparkles,
        translationKey: "shell:settings.items.modelProviders",
      },
      { label: "Automatic Routers", href: "/settings/automatic-routers", icon: Network, translationKey: "pages:automaticRouters.title" },
      { label: "Context Configuration", href: "/settings/context-layout", icon: ListTree, translationKey: "pages:contextLayout.title" },
      {
        label: "Prompts",
        href: "/settings/prompts",
        icon: MessageSquareText,
        translationKey: "shell:settings.items.prompts",
      },
      {
        label: "Task Flows",
        href: "/settings/task-flows",
        icon: ListTodo,
        translationKey: "shell:settings.items.taskFlows",
      },
      {
        label: "Shared Resources",
        href: "/settings/resources",
        icon: Archive,
        translationKey: "shell:settings.items.resources",
      },
      {
        label: "Agents",
        href: "/settings/agents",
        icon: Bot,
        translationKey: "shell:settings.items.agents",
      },
      {
        label: "Tools",
        href: "/settings/tools",
        icon: Wrench,
        translationKey: "shell:settings.items.tools",
      },
      {
        label: "Skills",
        href: "/settings/skills",
        icon: Package,
        translationKey: "shell:settings.items.skillCenter",
      },
      {
        label: "Capability Center",
        href: "/settings/capability-packs",
        icon: Boxes,
        translationKey: "shell:settings.items.capabilityPacks",
      },
      {
        label: "Capability Configuration",
        href: "/settings/capability-configuration",
        icon: Puzzle,
        translationKey: "shell:settings.items.capabilityConfiguration",
      },
      {
        label: "Public Variables",
        href: "/settings/variables",
        icon: KeyRound,
        translationKey: "shell:settings.items.variables",
      },
    ],
  },
  {
    groupKey: "observability", label: "Observability", translationKey: "observability:title",
    items: [
      { label: "Dashboard", href: "/settings/observability/dashboard", icon: LayoutDashboard, translationKey: "observability:dashboard" },
      { label: "Traces", href: "/settings/observability/traces", icon: Activity, translationKey: "observability:traces" },
      { label: "Metrics", href: "/settings/observability/metrics", icon: ChartNoAxesCombined, translationKey: "observability:metrics" },
      { label: "Logs", href: "/settings/observability/logs", icon: ScrollText, translationKey: "observability:logs" },
    ],
  },
  {
    groupKey: "integration",
    label: "Integration",
    translationKey: "shell:settings.groups.integration",
    items: [
      { label: "Code Repositories", href: "/settings/code-repositories", icon: GitBranch, translationKey: "shell:topic.repositorySettings" },
      { label: "Account", href: "/settings/external-accounts", icon: IdCard, translationKey: "shell:settings.items.externalAccounts" },
      {
        label: "MCP Servers",
        href: "/settings/mcp-servers",
        icon: Network,
        translationKey: "shell:settings.items.mcpServers",
      },
    ],
  },
  {
    groupKey: "administration",
    label: "Administration",
    translationKey: "shell:settings.groups.administration",
    items: [
      {
        label: "Workspace",
        href: "/admin/workspace",
        icon: Settings2,
        translationKey: "shell:settings.items.workspaceAdmin",
      },
      {
        label: "Session Management",
        href: "/settings/session-management",
        icon: MessageSquareText,
        translationKey: "shell:settings.items.sessionManagement",
      },
      {
        label: "Navigation Domains",
        href: "/admin/navigation/domains",
        icon: Network,
        translationKey: "shell:settings.items.navigationDomains",
      },
      {
        label: "Menu Pool",
        href: "/admin/navigation/menus",
        icon: PanelTop,
        translationKey: "shell:settings.items.menuPool",
      },
      {
        label: "Menu Arrangement",
        href: "/admin/navigation/menu-tree",
        icon: ListTree,
        translationKey: "shell:settings.items.menuArrangement",
      },
    ],
  },
] as const;

export interface CapabilitySettingsPageNavEntry {
  packId: string;
  packName: string;
  surfaceId: string;
  title: Record<string, string>;
  icon?: string;
}

export interface SettingsNavigationItemShape {
  label: string;
  href: string;
  icon?: LucideIcon;
  translationKey: string;
  /** Extra search terms (e.g. capability pack name/id) indexed by Cmd+K. */
  keywords?: readonly string[];
}

export interface SettingsNavigationGroupShape {
  groupKey: string;
  label: string;
  translationKey: string;
  items: readonly SettingsNavigationItemShape[];
}

export const CAPABILITY_EXTENSIONS_GROUP_KEY = "extensions";

export function localizeCapabilitySurfaceTitle(
  title: Record<string, string> | undefined,
  locale: string | undefined,
): string {
  if (!title) return "";
  const normalized = (locale ?? "").toLowerCase();
  const preferred = normalized.startsWith("zh") ? "zh-CN" : "en-US";
  const fallback = preferred === "zh-CN" ? "en-US" : "zh-CN";
  return title[preferred] || title[fallback] || Object.values(title)[0] || "";
}

/**
 * Append the dynamic "Extensions" settings group contributed by active
 * capability packs. The group is inserted before Administration when present.
 */
export function buildSettingsNavigationWithCapabilities<
  T extends SettingsNavigationGroupShape,
>(
  base: readonly T[],
  pages: readonly CapabilitySettingsPageNavEntry[],
  locale: string | undefined,
): SettingsNavigationGroupShape[] {
  const groups: SettingsNavigationGroupShape[] = base.map((group) => ({ ...group }));
  if (pages.length === 0) return groups;

  const items: SettingsNavigationItemShape[] = pages.map((page) => {
    const titleValues = Object.values(page.title ?? {}).filter(
      (value): value is string => typeof value === "string" && value.trim().length > 0,
    );
    const keywords = Array.from(new Set([
      page.packName,
      page.packId,
      page.surfaceId,
      ...titleValues,
    ].map((value) => value?.trim()).filter((value): value is string => Boolean(value))));
    return {
      label:
        localizeCapabilitySurfaceTitle(page.title, locale) ||
        page.packName ||
        page.surfaceId,
      href: capabilitySettingsPagePath(page.packId, page.surfaceId),
      icon: getNavigationIcon(page.icon) ?? PuzzleIcon,
      translationKey: "",
      keywords,
    };
  });

  const extensionsGroup: SettingsNavigationGroupShape = {
    groupKey: CAPABILITY_EXTENSIONS_GROUP_KEY,
    label: "Extensions",
    translationKey: "capability:settings.extensionsGroup",
    items,
  };

  const administrationIndex = groups.findIndex((group) => group.groupKey === "administration");
  if (administrationIndex >= 0) {
    groups.splice(administrationIndex, 0, extensionsGroup);
    return groups;
  }
  groups.push(extensionsGroup);
  return groups;
}
