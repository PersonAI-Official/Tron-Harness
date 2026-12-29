// This is a product-facing allowlist, not a YAML editor. New backend parameters
// stay hidden until they have a user-facing purpose, label and help text.
export const userSystemConfigGroups = [
  { id: "systemAgents", paths: [
    "systemAgents.codexCommand", "systemAgents.opencodeCommand", "systemAgents.dshCommand", "systemAgents.agyCommand",
  ] },
] as const;

export const externalAgentCommandDefaults = {
  "systemAgents.codexCommand": "codex",
  "systemAgents.opencodeCommand": "opencode",
  "systemAgents.dshCommand": "dsh",
  "systemAgents.agyCommand": "agy",
} as const;

export function defaultExternalAgentCommand(path: string) {
  return Object.entries(externalAgentCommandDefaults).find(([key]) => key === path)?.[1];
}
