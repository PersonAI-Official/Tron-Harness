import { useEffect, useId } from "react";

interface CapabilityChatWindowEntry {
  floating: boolean;
  order: number;
}

const visibleWindows = new Map<string, CapabilityChatWindowEntry>();
let order = 0;

/**
 * Which visible chat window owns `tron:capability-insert-draft` /
 * `tron:capability-attach-context` events. A visible in-page chat window wins
 * over the floating main-assistant window; otherwise the most recently mounted
 * visible floating window owns them. Hidden tabs and collapsed floating
 * windows never register.
 */
export function isCapabilityChatWindowTarget(id: string): boolean {
  if (!visibleWindows.has(id)) return false;
  const entries = [...visibleWindows.entries()];
  const inPage = entries.filter(([, entry]) => !entry.floating);
  const candidates = inPage.length ? inPage : entries;
  candidates.sort((left, right) => right[1].order - left[1].order);
  return candidates[0]?.[0] === id;
}

export function useCapabilityChatWindow(visible: boolean, floating: boolean): string {
  const id = useId();
  useEffect(() => {
    if (!visible) return;
    order += 1;
    visibleWindows.set(id, { floating, order });
    return () => {
      visibleWindows.delete(id);
    };
  }, [id, visible, floating]);
  return id;
}
