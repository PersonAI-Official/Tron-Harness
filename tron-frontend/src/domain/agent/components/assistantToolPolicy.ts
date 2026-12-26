import type { PlatformToolRecord, ToolAssignmentMode } from "../model";

/**
 * `all_platform_tools` only matches the built-in `tron.platform` tools, never
 * MCP tools (their authority is admitted separately by `mcpAccessMode`) and
 * never coding/terminal/document/network/connector tools.
 * Prefer the API's `platformBuiltin` flag; the legacy heuristic only trusts an
 * explicit `tron.platform` category on a non-MCP domain.
 */
export function isPlatformTool(tool: PlatformToolRecord): boolean {
  if (typeof tool.platformBuiltin === "boolean") return tool.platformBuiltin;
  return tool.category?.code === "tron.platform"
    && typeof tool.domainCode === "string"
    && tool.domainCode.length > 0
    && !tool.domainCode.startsWith("mcp.");
}

export function assistantToolsForRule(tools: PlatformToolRecord[], mode: ToolAssignmentMode, categories: string[], selectedTools: string[] = []): PlatformToolRecord[] {
  const byCode = new Map(tools.map((tool) => [tool.toolCode, tool]));
  const result = new Map<string, PlatformToolRecord>();
  for (const tool of tools) {
    if (tool.assignable === false) continue;
    // Candidate selection always evaluates the original tool, so an
    // all_platform_tools match may be replaced by a `tron.assistant` alias.
    const selected = mode === "all_tools"
      || (mode === "all_platform_tools" && isPlatformTool(tool))
      || (mode === "all_read_only_tools" && tool.operationKind === "query")
      || (mode === "selected_categories" && (categories.includes(tool.category?.code ?? "") || (categories.includes("readonly") && tool.operationKind === "query")))
      || (mode === "selected_tools" && selectedTools.includes(tool.toolCode));
    if (!selected) continue;
    const actual = tool.assistantAssignable === false ? byCode.get(tool.assistantReplacementToolCode ?? "") : tool;
    if (actual && actual.assignable !== false && actual.assistantAssignable !== false) result.set(actual.toolCode, actual);
  }
  return [...result.values()];
}

export function hasAssistantToolAlias(tool: PlatformToolRecord): boolean {
  return Boolean(tool.assistantReplacementToolCode);
}
