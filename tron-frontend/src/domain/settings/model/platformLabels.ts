import type {
  CapabilityRuntimeKind,
  CenterPack,
  PlatformScope,
  PlatformTarget,
} from "../api/capabilityCenterApi";

const OS_LABELS: Record<string, string> = {
  macos: "macOS",
  windows: "Windows",
  linux: "Linux",
  wsl: "WSL2",
};

const ARCH_LABELS: Record<string, string> = {
  aarch64: "arm64",
  x86_64: "x86_64",
};

export function formatPlatformTarget(target: PlatformTarget): string {
  const os = OS_LABELS[target.os] ?? target.os;
  const arch = ARCH_LABELS[target.arch] ?? target.arch;
  return `${os} ${arch}`;
}

export function formatPlatformSummary(
  scope: PlatformScope,
  platforms: PlatformTarget[],
  universalLabel: string
): string {
  if (scope === "universal" || platforms.length === 0) {
    return universalLabel;
  }
  return platforms.map(formatPlatformTarget).join(", ");
}

export function normalizeCapabilityRuntime(
  runtime: string | null | undefined
): CapabilityRuntimeKind | null {
  switch ((runtime ?? "").trim().toLowerCase()) {
    case "declarative":
      return "declarative";
    case "wasm":
      return "wasm";
    case "native":
      return "native";
    default:
      return null;
  }
}

/** Derives a printable target from a `<os>-<arch>` platform key. */
export function platformTargetFromKey(
  platformKey: string | null | undefined
): PlatformTarget | null {
  const value = (platformKey ?? "").trim();
  if (!value || value === "any") return null;
  const separator = value.lastIndexOf("-");
  if (separator <= 0 || separator === value.length - 1) return null;
  return {
    os: value.slice(0, separator),
    arch: value.slice(separator + 1),
    platformKey: value,
  };
}

export interface CapabilityTierLabels {
  universal: string;
  declarative: string;
  wasm: string;
  native: string;
  platformCount: (count: number) => string;
}

/**
 * Renders the three-tier capability model: "all platforms · declarative",
 * "all platforms · WASM sandbox" or "native binary · <os>-<arch>". Backends
 * that do not report `runtime` keep the former platform-scope label.
 */
export function formatCapabilityTierLabel(
  pack: Pick<CenterPack, "runtime" | "platform" | "platformScope" | "platforms">,
  labels: CapabilityTierLabels
): string {
  const runtime = normalizeCapabilityRuntime(pack.runtime);
  if (runtime === "declarative") return labels.declarative;
  if (runtime === "wasm") return labels.wasm;
  if (runtime === "native") {
    const targets =
      pack.platforms.length > 0
        ? pack.platforms
        : [platformTargetFromKey(pack.platform)].filter(
            (target): target is PlatformTarget => target !== null
          );
    const targetLabel =
      targets.length === 0
        ? ""
        : targets.length === 1
        ? formatPlatformTarget(targets[0])
        : labels.platformCount(targets.length);
    return targetLabel ? `${labels.native} · ${targetLabel}` : labels.native;
  }
  return formatPlatformSummary(pack.platformScope, pack.platforms, labels.universal);
}

export function safeGithubRepoUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const parsed = new URL(url);
    if (
      parsed.protocol === "https:" &&
      parsed.hostname === "github.com" &&
      !parsed.username &&
      !parsed.password
    ) {
      return parsed.toString();
    }
  } catch {
    return null;
  }
  return null;
}

export function formatByteSize(bytes: number | null | undefined, locale: string): string {
  if (bytes == null) return "—";
  const unit = bytes >= 1024 * 1024 ? "MiB" : bytes >= 1024 ? "KiB" : "B";
  const divisor = unit === "MiB" ? 1024 * 1024 : unit === "KiB" ? 1024 : 1;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(
    bytes / divisor
  )} ${unit}`;
}
