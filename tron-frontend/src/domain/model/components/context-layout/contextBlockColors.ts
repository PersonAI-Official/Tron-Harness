// Stable identities keep the chart and editor aligned when blocks are reordered.
// Use the active skin's categorical chart colors, including monochrome skins.
const chart = (index: number) => `var(--chart-${index})`;
const blend = (first: number, second: number) => `color-mix(in oklab, ${chart(first)}, ${chart(second)})`;
const colors: Record<string, string> = {
  protocol: chart(4),
  seed_prompt_prefix: chart(1),
  tool_domains: chart(3),
  agent_directory: blend(1, 4),
  "skills.catalog": chart(5),
  runtime_identity: blend(2, 4),
  topic_memo: blend(1, 3),
  project_instructions: blend(2, 5),
  current_session_history: chart(2),
  execution_context: blend(4, 5),
};

export function contextBlockColor(id: string): string {
  if (colors[id]) return colors[id];
  const hash = [...id].reduce((value, character) => (value * 31 + character.charCodeAt(0)) >>> 0, 0);
  return chart(hash % 5 + 1);
}
