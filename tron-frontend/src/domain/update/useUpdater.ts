import { useCallback, useEffect, useMemo, useState } from "react";

import {
  DesktopBridge,
  type UpdateStatus,
} from "@/shared/desktop/DesktopBridge";

export function useUpdater() {
  const bridge = useMemo(() => new DesktopBridge(), []);
  const [status, setStatus] = useState<UpdateStatus>({ type: "idle" });
  const isDesktop = bridge.isElectron();

  useEffect(() => {
    if (!isDesktop) return undefined;

    let active = true;
    const stopListening = bridge.onUpdateStatus((nextStatus) => {
      if (active) setStatus(nextStatus);
    });

    void bridge.getUpdateStatus()
      .then((nextStatus) => {
        if (active) setStatus(nextStatus);
      })
      .catch(() => undefined);

    return () => {
      active = false;
      stopListening();
    };
  }, [bridge, isDesktop]);


  const check = useCallback(async () => {
    const nextStatus = await bridge.checkUpdate("");
    setStatus(nextStatus);
    return nextStatus;
  }, [bridge]);

  const startDownload = useCallback(async () => {
    const started = await bridge.startDownloadUpdate("");
    return started;
  }, [bridge]);

  const apply = useCallback(async () => {
    const applied = await bridge.applyUpdate();
    return applied;
  }, [bridge]);

  return {
    apply,
    bridge,
    check,
    isDesktop,
    startDownload,
    status,
  };
}

export type { UpdateStatus };
