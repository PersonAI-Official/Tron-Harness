import { useEffect, useState } from "react";
import { chatApiEndpoints } from "@/domain/chat/api";
import type { SessionDirectoryContextData } from "@/domain/chat/model/SessionDirectoryContext";
import { useServiceQueryState } from "@/shared/api/serviceConfig";

const empty = (): SessionDirectoryContextData => ({ projectCode: null, workingDirectory: null });

export function useSessionDirectoryContext(sessionCode: string, active: boolean, runKey: string) {
  const [focusRevision, setFocusRevision] = useState(0);
  useEffect(() => {
    if (!active) return;
    const refresh = () => setFocusRevision((value) => value + 1);
    window.addEventListener("focus", refresh);
    window.addEventListener("tron:directories-changed", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      window.removeEventListener("tron:directories-changed", refresh);
    };
  }, [active]);
  const query = useServiceQueryState<SessionDirectoryContextData>({
    domain: "chat",
    enabled: active && Boolean(sessionCode),
    endpoint: chatApiEndpoints.getSessionDirectoryContext,
    params: { sessionCode },
    deps: [sessionCode],
    refreshKey: `${runKey}:${focusRevision}`,
    apiInitialData: empty,
    mockData: empty,
    suppressErrorToast: true,
  });
  useEffect(() => {
    if (!active || !sessionCode || query.loading) return;
    const timer = window.setTimeout(query.retry, 3000);
    return () => window.clearTimeout(timer);
  }, [active, sessionCode, query.loading, query.data, query.retry]);
  return query;
}
