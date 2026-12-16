import type { PlatformScope, PlatformTarget } from "../api/capabilityCenterApi";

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
