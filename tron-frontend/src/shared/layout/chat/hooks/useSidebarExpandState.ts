import { useCallback, useEffect, useState } from "react";

const STORAGE_KEY = "tron.sidebar.expandState";

function readExpandMap(): Record<string, boolean> {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, boolean>)
      : {};
  } catch {
    return {};
  }
}

function writeExpandValue(key: string, value: boolean) {
  try {
    const next = readExpandMap();
    next[key] = value;
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage quota or access errors.
  }
}

export function readSidebarExpandState(key: string, fallback = true): boolean {
  const map = readExpandMap();
  return typeof map[key] === "boolean" ? map[key] : fallback;
}

export function useSidebarExpandState(key: string, fallback = true) {
  const [open, setOpenState] = useState<boolean>(() =>
    readSidebarExpandState(key, fallback),
  );

  useEffect(() => {
    setOpenState(readSidebarExpandState(key, fallback));
  }, [key, fallback]);

  const setOpen = useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      setOpenState((prev) => {
        const value = typeof next === "function" ? next(prev) : next;
        writeExpandValue(key, value);
        return value;
      });
    },
    [key],
  );

  return [open, setOpen] as const;
}
