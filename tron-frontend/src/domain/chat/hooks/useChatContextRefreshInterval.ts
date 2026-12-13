import { useEffect, useState } from "react";

/** Poll visible chat data only. Resume immediately when the window returns. */
export function useChatContextRefreshInterval(sessionCode: string, enabled: boolean, intervalMs = 2_000) {
  const [refreshKey, setRefreshKey] = useState(0);

  useEffect(() => {
    if (!sessionCode || !enabled) return;
    const refresh = () => setRefreshKey((current) => current + 1);
    let timer: number | undefined;
    const syncVisibility = () => {
      window.clearInterval(timer);
      if (!document.hidden) {
        refresh();
        timer = window.setInterval(refresh, intervalMs);
      }
    };
    if (!document.hidden) timer = window.setInterval(refresh, intervalMs);
    document.addEventListener("visibilitychange", syncVisibility);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", syncVisibility);
    };
  }, [sessionCode, enabled, intervalMs]);

  return refreshKey;
}
