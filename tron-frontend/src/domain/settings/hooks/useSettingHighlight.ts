import { useEffect } from "react";
import { useLocation, useNavigate } from "react-router";

export const settingHighlightParam = "setting";

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function escapeAttrValue(value: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    return CSS.escape(value);
  }
  return value.replaceAll("\\", "\\\\").replaceAll("\"", "\\\"");
}

/**
 * Watches the `?setting=<id>` query parameter while inside SettingsShell,
 * waits for the target `[data-setting-id="<id>"]` element to mount (including
 * across lazy route transitions), scrolls it into view, and applies a brief
 * highlight attribute (`data-setting-highlighted="true"`).
 */
export function useSettingHighlight() {
  const location = useLocation();
  const navigate = useNavigate();

  useEffect(() => {
    const params = new URLSearchParams(location.search);
    const targetId = params.get(settingHighlightParam);
    if (!targetId) return;

    const selector = `[data-setting-id="${escapeAttrValue(targetId)}"]`;
    let highlightedEl: HTMLElement | null = null;
    let clearTimer: number | undefined;
    let stopObserverTimer: number | undefined;
    let observer: MutationObserver | null = null;
    let located = false;

    const applyHighlight = (element: HTMLElement) => {
      located = true;
      highlightedEl = element;
      observer?.disconnect();
      observer = null;

      window.requestAnimationFrame(() => {
        element.scrollIntoView({
          behavior: prefersReducedMotion() ? "auto" : "smooth",
          block: "center",
        });
        element.setAttribute("data-setting-highlighted", "true");
      });

      clearTimer = window.setTimeout(() => {
        element.removeAttribute("data-setting-highlighted");
        const nextParams = new URLSearchParams(location.search);
        if (nextParams.get(settingHighlightParam) === targetId) {
          nextParams.delete(settingHighlightParam);
          const nextSearch = nextParams.toString();
          navigate(
            {
              pathname: location.pathname,
              search: nextSearch ? `?${nextSearch}` : "",
              hash: location.hash,
            },
            { replace: true, state: location.state },
          );
        }
      }, 2200);
    };

    const tryLocate = (): boolean => {
      const container = document.querySelector("[data-settings-content]") ?? document;
      const found = container.querySelector<HTMLElement>(selector);
      if (found) {
        applyHighlight(found);
        return true;
      }
      return false;
    };

    if (!tryLocate()) {
      const root = document.querySelector("[data-settings-content]") ?? document.body;
      observer = new MutationObserver(() => {
        if (!located) {
          tryLocate();
        }
      });
      observer.observe(root, { childList: true, subtree: true });

      stopObserverTimer = window.setTimeout(() => {
        observer?.disconnect();
        observer = null;
      }, 2500);
    }

    return () => {
      observer?.disconnect();
      if (clearTimer !== undefined) window.clearTimeout(clearTimer);
      if (stopObserverTimer !== undefined) window.clearTimeout(stopObserverTimer);
      highlightedEl?.removeAttribute("data-setting-highlighted");
    };
  }, [location.hash, location.key, location.pathname, location.search, location.state, navigate]);
}
