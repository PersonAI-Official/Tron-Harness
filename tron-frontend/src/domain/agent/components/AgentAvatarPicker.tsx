import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check } from "lucide-react";
import { SelectInput } from "@/components/forms";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { SelectItem } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import {
  BUILTIN_AGENT_AVATAR_SOURCE,
  DEFAULT_AGENT_AVATAR_ID,
  getFallbackAgentAvatarOption,
  registerAgentAvatarSource,
  resolveLocalizedAvatarLabel,
  useAgentAvatarRegistry,
  type AgentAvatarOption,
} from "../model/agentAvatarRegistry";

export const SYSTEM_AGENT_AVATAR_IDS: Readonly<Record<string, string>> = { codex: "codex", dsh: "deepseek", opencode: "opencode", agy: "antigravity" };
const systemAvatarImages: Record<string, string> = {
  codex: "/agent-brands/codex-pixel.png",
  deepseek: "/agent-brands/deepseek-pixel.png",
  opencode: "/agent-brands/opencode-pixel.png",
  antigravity: "/agent-brands/antigravity-pixel.png",
};

export const BUILTIN_AGENT_AVATAR_IDS = ["codex", "deepseek", "opencode", "antigravity", "robot", "fox", "cat", "owl", "astronaut", "wizard", "panda", "frog", "penguin", "raccoon", "rabbit", "dragon", "sun", "moon", "earth", "mars", "mercury", "jupiter", "pig", "dog", "cow", "sheep", "horse", "snake", "rat", "chinese-dragon", "kucha", "black-hole", "neo", "red-blue-pills", "tibo"] as const;
const assets = import.meta.glob<string>("../assets/avatars/*.webp", { eager: true, query: "?url", import: "default" });

const builtinAvatarOptions: readonly AgentAvatarOption[] = BUILTIN_AGENT_AVATAR_IDS.map((id) => ({
  id,
  source: BUILTIN_AGENT_AVATAR_SOURCE,
  groupId: BUILTIN_AGENT_AVATAR_SOURCE,
  src: systemAvatarImages[id] ?? assets[`../assets/avatars/${id}.webp`],
  pixelated: true,
}));

// Priority 0 ensures bundled avatars always precede dynamic providers and cannot be shadowed.
registerAgentAvatarSource({
  id: BUILTIN_AGENT_AVATAR_SOURCE,
  priority: 0,
  list: () => builtinAvatarOptions,
});

function AvatarImage({
  option,
  version,
  alt,
  className,
}: {
  option: AgentAvatarOption | undefined;
  version: number;
  alt: string;
  className?: string;
}) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);

  useEffect(() => {
    setFailedSrc(null);
  }, [option?.src, version]);

  const effectiveOption = option && failedSrc === option.src
    ? getFallbackAgentAvatarOption()
    : option;
  const src = effectiveOption?.src ?? assets[`../assets/avatars/${DEFAULT_AGENT_AVATAR_ID}.webp`];
  const pixelated = effectiveOption?.pixelated !== false;

  return (
    <img
      src={src}
      alt={alt}
      width={64}
      height={64}
      draggable={false}
      onError={() => {
        if (option && option.id !== DEFAULT_AGENT_AVATAR_ID) {
          setFailedSrc(option.src);
        }
      }}
      className={cn("object-cover", pixelated && "[image-rendering:pixelated]", className)}
    />
  );
}

export function AgentAvatar({ avatarId, alt = "", className }: { avatarId?: string; alt?: string; className?: string }) {
  const snapshot = useAgentAvatarRegistry();
  const option = (avatarId ? snapshot.byId.get(avatarId) : undefined)
    ?? snapshot.byId.get(DEFAULT_AGENT_AVATAR_ID)
    ?? snapshot.options[0];
  return <AvatarImage option={option} version={snapshot.version} alt={alt} className={className} />;
}

export function AgentAvatarPicker({ value, disabled, onChange }: { value: string; disabled?: boolean; onChange: (id: string) => void }) {
  const { t, i18n } = useTranslation("pages");
  const snapshot = useAgentAvatarRegistry();
  const { options, byId, version } = snapshot;
  const label = t("workspaceAgents.internal.avatar.label", { defaultValue: "Avatar" });
  const filterLabel = t("workspaceAgents.internal.avatar.filterLabel", { defaultValue: "Avatar source" });
  const selectedOption = byId.get(value)
    ?? byId.get(DEFAULT_AGENT_AVATAR_ID)
    ?? options[0];
  const selectedId = selectedOption?.id ?? DEFAULT_AGENT_AVATAR_ID;

  const translateBuiltin = (id: string) => t(`workspaceAgents.internal.avatar.${id}`, { defaultValue: id });
  const optionLabel = (option: AgentAvatarOption) => resolveLocalizedAvatarLabel(option, i18n.language || "zh-CN", translateBuiltin);

  const groups = useMemo(() => {
    const grouped = new Map<string, { id: string; label: string; items: AgentAvatarOption[] }>();
    for (const option of options) {
      let group = grouped.get(option.groupId);
      if (!group) {
        const groupLabel = option.source === BUILTIN_AGENT_AVATAR_SOURCE
          ? t("workspaceAgents.internal.avatar.groups.builtin", { defaultValue: "Built-in" })
          : option.groupLabel || t("workspaceAgents.internal.avatar.groups.packFallback", { defaultValue: "Capability packs" });
        group = { id: option.groupId, label: groupLabel, items: [] };
        grouped.set(option.groupId, group);
      }
      group.items.push(option);
    }
    return Array.from(grouped.values());
  }, [options, t]);

  const [selectedGroupId, setSelectedGroupId] = useState<string>(BUILTIN_AGENT_AVATAR_SOURCE);
  const activeGroup = groups.find((group) => group.id === selectedGroupId)
    ?? groups.find((group) => group.id === BUILTIN_AGENT_AVATAR_SOURCE)
    ?? groups[0];
  const activeGroupId = activeGroup?.id ?? BUILTIN_AGENT_AVATAR_SOURCE;

  return <fieldset disabled={disabled} className="space-y-2">
    <legend className="sr-only">{label}</legend>
    <div className="flex w-full items-center justify-between gap-2">
      <span aria-hidden="true" className="text-sm font-medium">{label}</span>
      <SelectInput
        size="sm"
        aria-label={filterLabel}
        value={activeGroupId}
        disabled={disabled}
        className="w-44"
        onValueChange={(next) => {
          if (typeof next === "string") setSelectedGroupId(next);
        }}
      >
        {groups.map((group) => (
          <SelectItem key={group.id} value={group.id}>
            {group.label}
          </SelectItem>
        ))}
      </SelectInput>
    </div>
    <div className="grid w-full grid-cols-[clamp(7rem,38%,20rem)_minmax(0,1fr)] gap-2">
      <div className="relative aspect-square min-w-0 overflow-hidden rounded-2xl">
        <AvatarImage option={selectedOption} version={version} alt={selectedOption ? optionLabel(selectedOption) : label} className="absolute inset-0 size-full" />
      </div>
      <div className="relative min-h-0">
        <div className="absolute inset-0">
          <ScrollArea scrollbarGutter>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(3.25rem,1fr))] gap-2 p-1" role="group" aria-label={activeGroup ? `${label} · ${activeGroup.label}` : label}>
              {(activeGroup?.items ?? []).map((option) => {
                const itemLabel = optionLabel(option);
                const selected = selectedId === option.id;
                return (
                  <Button
                    key={option.id}
                    type="button"
                    variant="outline"
                    size="icon"
                    aria-pressed={selected}
                    aria-label={itemLabel}
                    title={itemLabel}
                    className={cn(
                      "relative aspect-square size-full overflow-hidden rounded-lg border-0 p-0 transition-opacity hover:opacity-80 motion-reduce:transition-none",
                      selected && "ring-2 ring-[var(--color-focus-ring,var(--color-primary))] ring-offset-2 ring-offset-[var(--color-surface)]",
                    )}
                    onClick={() => onChange(option.id)}
                  >
                    <AvatarImage option={option} version={version} alt="" className="size-full" />
                    {selected ? (
                      <span className="absolute bottom-0 right-0 rounded-tl bg-[var(--color-primary)] p-0.5 text-[var(--color-on-primary)]">
                        <Check size={10} aria-hidden="true" />
                      </span>
                    ) : null}
                  </Button>
                );
              })}
            </div>
          </ScrollArea>
        </div>
      </div>
    </div>
  </fieldset>;
}
