import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { fetchModelSelectOptions } from "@/domain/model/api";
import { MODEL_PROVIDERS_UPDATED_EVENT } from "@/shared/lib/shellEvents";
import { useProfileStore } from "@/store/profileStore";
import { contextModelDisplayName } from "../model/contextAssemblyReport";

export const contextModelLabelQueryKey = ["context-model-label"] as const;

/** Provider/model metadata follows the recorded model identity, including saved reports. */
export function useContextModelLabel(modelCode: string | null, workspaceCode = "") {
  const queryClient = useQueryClient();
  const user = useProfileStore((state) => state.session?.user.userCode ?? "");
  const { t, i18n } = useTranslation("pages");

  useEffect(() => {
    const refresh = () => {
      void queryClient.invalidateQueries({ queryKey: contextModelLabelQueryKey });
    };
    window.addEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
    return () => window.removeEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refresh);
  }, [queryClient]);

  const query = useQuery({
    queryKey: [...contextModelLabelQueryKey, user, workspaceCode, modelCode, i18n.resolvedLanguage],
    enabled: Boolean(user && modelCode),
    queryFn: ({ signal }) => fetchModelSelectOptions(workspaceCode, signal),
    staleTime: 30_000,
    retry: false,
  });
  const label = contextModelDisplayName(modelCode, query.data ?? []);
  return label || t(query.isFetching
    ? "chat.shortTermMemory.contextPanel.loadingModel"
    : "chat.shortTermMemory.contextPanel.modelUnavailable");
}
