import { toastManager } from "@/components/ui/toast";
import { lazy, useEffect } from "react";
import { Navigate, Route, Routes, useNavigate } from "react-router";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import RouteLoadingFallback from "./route-page/RouteLoadingFallback";
import SuspendedRoute from "./route-page/SuspendedRoute";
import { TabPanelRegistryProvider } from "@/shared/layout/content/TabPanelRegistry";
import { FilePanelHostProvider } from "@/shared/layout/content/FilePanelHostProvider";
import { LocalProfilesPage } from "@/domain/profile/pages/LocalProfilesPage";
import { useProfileStore } from "@/store/profileStore";
import { useObservabilitySettings } from "@/domain/observability/hooks/useObservability";
import { notifyModelProvidersUpdated } from "@/shared/lib/shellEvents";

const AppRoutePage = lazy(() => import("./route-page/AppRoutePage"));

export default function RoutedApp() {
  const { t } = useTranslation("pages");
  const navigate = useNavigate();
  useEffect(() => {
    let lastPrompt = 0;
    function offerProvider(event: Event) {
      const code = (event as CustomEvent<string>).detail;
      if (code === "AGENT_MODEL_REQUIRED") {
        notifyModelProvidersUpdated();
        if (Date.now() - lastPrompt < 10_000 || window.location.pathname.startsWith("/settings/model-providers")) return;
        lastPrompt = Date.now();
        toastManager.add({
          type: "warning",
          description: t("modelSetupGuide.noAvailableModel.description"),
          actionProps: {
            children: t("modelSetupGuide.actions.manageProviders"),
            onClick: () => navigate("/settings/model-providers", {
              state: {
                from: `${window.location.pathname}${window.location.search}`,
                fromSetupGuide: true,
              },
            }),
          },
        });
        return;
      }
      if (!["101026001", "101026002", "MODEL_PROVIDER_AUTH_REQUIRED"].includes(code)) return;
      if (Date.now() - lastPrompt < 10_000 || window.location.pathname.startsWith("/settings/model-providers")) return;
      lastPrompt = Date.now();
      toastManager.add({
        type: "info",
        description: t("modelProviders.messages.connectRequired"),
        actionProps: {
          children: t("modelProviders.actions.authorize"),
          onClick: () => navigate("/settings/model-providers/detail?providerCode=PersonAi"),
        },
      });
    }
    window.addEventListener("tron:api-error", offerProvider);
    return () => window.removeEventListener("tron:api-error", offerProvider);
  }, [navigate, t]);
  const status = useProfileStore((state) => state.status);
  const initialize = useProfileStore((state) => state.initialize);
  useEffect(() => { void initialize(); }, [initialize]);
  useObservabilitySettings(status === "ready");
  if (status === "checking") return <RouteLoadingFallback fullScreen />;
  if (status === "failed") return <div className="grid h-screen place-items-center">
    <Button onClick={() => void initialize()}>{t("localProfiles.retry")}</Button>
  </div>;

  return (
    <FilePanelHostProvider>
      <TabPanelRegistryProvider>
          <Routes>
            <Route path="/" element={<Navigate replace to="/workspace" />} />
            <Route path="/awakening" element={<Navigate replace to="/workspace" />} />
            <Route path="/profiles" element={<Navigate replace to="/workspace" />} />
            <Route path="/local-profiles" element={<LocalProfilesPage />} />
            <Route path="/home" element={<Navigate replace to="/workspace" />} />
            <Route
              path="/design-standard"
              element={<Navigate replace to="/workspace" />}
            />
            <Route
              path="/settings"
              element={
                  <Navigate replace to="/settings/general" />
              }
            />
            <Route
              path="/resource-management/files/new"
              element={
                  <Navigate replace to="/resource-management/files" />
              }
            />
            <Route
              path="*"
              element={
                  <SuspendedRoute fullScreen>
                    <AppRoutePage />
                  </SuspendedRoute>
              }
            />
          </Routes>
      </TabPanelRegistryProvider>
    </FilePanelHostProvider>
  );
}
