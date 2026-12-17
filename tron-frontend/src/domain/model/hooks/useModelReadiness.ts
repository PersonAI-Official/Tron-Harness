import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { fetchModelReadiness } from "@/domain/model/api/modelApi";
import { CAPABILITY_RESOURCES_CHANGED } from "@/domain/skill/api/skillApi";
import { MODEL_PROVIDERS_UPDATED_EVENT } from "@/shared/lib/shellEvents";
import { useProfileStore } from "@/store/profileStore";

export const modelReadinessQueryKey = ["model-providers", "readiness"] as const;

export function modelReadinessQueryKeyForProfile(profileKey: string) {
  return [...modelReadinessQueryKey, profileKey] as const;
}

export function useModelReadiness(options?: { enabled?: boolean }) {
  const queryClient = useQueryClient();
  const profileStatus = useProfileStore((state) => state.status);
  const profileKey = useProfileStore((state) => state.session?.user.userCode ?? "anonymous");
  const enabled = (options?.enabled ?? true) && profileStatus === "ready";

  useEffect(() => {
    const refresh = () => {
      void queryClient.invalidateQueries({ queryKey: modelReadinessQueryKey });
    };
    window.addEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, refresh);
    return () => {
      window.removeEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
      window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, refresh);
    };
  }, [queryClient]);

  return useQuery({
    queryKey: modelReadinessQueryKeyForProfile(profileKey),
    queryFn: ({ signal }) => fetchModelReadiness(signal),
    enabled,
    staleTime: 30_000,
    refetchOnWindowFocus: true,
  });
}
