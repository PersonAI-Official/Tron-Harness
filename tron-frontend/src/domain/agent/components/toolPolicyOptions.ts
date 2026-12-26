import type { McpAccessMode, ToolAssignmentMode } from "../model";

export interface ToolPolicyOption<Value extends string> {
  value: Value;
  /** Key under `workspaceAgents.internal`. */
  labelKey: string;
  defaultLabel: string;
}

/**
 * Shared tool assignment options for Agents and PersonAI.
 * Order is frozen by the API contract: all tools first, then narrowing rules.
 */
export const toolAssignmentModeOptions: readonly ToolPolicyOption<ToolAssignmentMode>[] = [
  { value: "all_tools", labelKey: "modes.allTools", defaultLabel: "All tools" },
  { value: "all_platform_tools", labelKey: "modes.allPlatformTools", defaultLabel: "All platform tools" },
  { value: "all_read_only_tools", labelKey: "modes.allReadOnlyTools", defaultLabel: "All read-only tools" },
  { value: "selected_categories", labelKey: "modes.selectedCategories", defaultLabel: "Selected categories" },
  { value: "selected_tools", labelKey: "modes.selectedTools", defaultLabel: "Selected tools" },
];

/** MCP access is independent from tool assignment. */
export const mcpAccessModeOptions: readonly ToolPolicyOption<McpAccessMode>[] = [
  { value: "all_enabled_servers", labelKey: "modes.allEnabledServers", defaultLabel: "All enabled servers" },
  { value: "selected_servers", labelKey: "modes.selectedServers", defaultLabel: "Selected servers" },
  { value: "disabled", labelKey: "modes.mcpDisabled", defaultLabel: "Disabled" },
];
