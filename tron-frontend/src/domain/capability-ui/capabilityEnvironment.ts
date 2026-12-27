import { useEffect, useState } from "react";

import { getCurrentLocale, i18n } from "@/i18n";
import { useTabStore } from "@/store/tabStore";

import type { CapabilityAppearance } from "./types";

/** Resolve the current appearance from the same DOM signals the theme engine uses. */
export function readCapabilityAppearance(): CapabilityAppearance {
  if (typeof document === "undefined") return "light";
  const root = document.documentElement;
  const theme = root.dataset.theme ?? "";
  if (theme.includes("dark")) return "dark";
  if (root.classList.contains("dark")) return "dark";
  if (root.style.colorScheme === "dark") return "dark";
  if (root.dataset.tronColorMode === "dark") return "dark";
  return "light";
}

/** Current workspace code; nullable because the shell may not have selected one yet. */
export function getCapabilityWorkspaceCode(): string | null {
  try {
    return useTabStore.getState().workspaceCode ?? null;
  } catch {
    return null;
  }
}

export interface CapabilityEnvironment {
  locale: string;
  appearance: CapabilityAppearance;
  workspaceCode: string | null;
}

/**
 * Live locale / appearance / workspace values for slot components. SlotOutlet
 * renders plugins with these values so a language or theme switch re-renders
 * the plugin tree with fresh props; the `ctx` getters read the same sources.
 */
export function useCapabilityEnvironment(): CapabilityEnvironment {
  const workspaceCode = useTabStore((state) => state.workspaceCode ?? null);
  const [locale, setLocale] = useState<string>(() => getCurrentLocale());
  const [appearance, setAppearance] = useState<CapabilityAppearance>(() => readCapabilityAppearance());

  useEffect(() => {
    if (typeof window === "undefined" || typeof document === "undefined") return;
    const updateLocale = () => setLocale(getCurrentLocale());
    const updateAppearance = () => {
      const next = readCapabilityAppearance();
      setAppearance((previous) => (previous === next ? previous : next));
    };
    i18n.on("languageChanged", updateLocale);
    window.addEventListener("storage", updateLocale);
    const observer = new MutationObserver(updateAppearance);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "style", "data-theme", "data-skin", "data-tron-color-mode", "lang"],
    });
    observer.observe(document.body, {
      attributes: true,
      attributeFilter: ["class", "style", "data-skin"],
    });
    updateLocale();
    updateAppearance();
    return () => {
      i18n.off("languageChanged", updateLocale);
      window.removeEventListener("storage", updateLocale);
      observer.disconnect();
    };
  }, []);

  return { locale, appearance, workspaceCode };
}
