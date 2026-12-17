import { useEffect } from "react";
import { useTabVisibility } from "@/components/editable-tabs";
import { CAPABILITY_RESOURCES_CHANGED } from "@/domain/skill/api/skillApi";
import { MODEL_PROVIDERS_UPDATED_EVENT } from "@/shared/lib/shellEvents";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { assistantQueryKeys, listAssistants } from "../api/assistantApi";

export function useAssistants() {
  const active = useTabVisibility();
  const queryClient = useQueryClient();

  useEffect(() => {
    const refresh = () => {
      void queryClient.invalidateQueries({ queryKey: assistantQueryKeys.all });
    };
    window.addEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, refresh);
    return () => {
      window.removeEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
      window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, refresh);
    };
  }, [queryClient]);

  return useQuery({ enabled: active, queryKey: assistantQueryKeys.all, queryFn: ({ signal }) => listAssistants(signal), refetchInterval: active ? 15000 : false });
}
