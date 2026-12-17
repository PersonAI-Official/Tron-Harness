import { useNavigate } from "react-router";
import { useTranslation } from "react-i18next";
import { useModelSetupGuard } from "@/domain/model/components/ModelSetupGuardProvider";
import { useTabStore } from "@/store/tabStore";

/** A draft is a local tab. Only the first submission creates a server session. */
export function useCreateChatTab(workspaceCode: string, projectCode?: string, directoryCode?: string) {
  const navigate = useNavigate();
  const { t } = useTranslation("shell");
  const { ensureChatModelReady } = useModelSetupGuard();

  function create(targetDirectoryCode = directoryCode, initialChatMessage?: string) {
    if (!workspaceCode) return;
    if (!ensureChatModelReady()) return;
    const draftCode = crypto.randomUUID();
    const params = new URLSearchParams({ draftCode, workspaceCode });
    if (projectCode) params.set("projectCode", projectCode);
    if (targetDirectoryCode) params.set("directoryCode", targetDirectoryCode);
    const path = `/chats?${params}`;
    const tabStore = useTabStore.getState();
    const existingDraftTab = tabStore.tabs.find((tab) => tab.activeNav?.startsWith("chat-draft:"));
    if (existingDraftTab) {
      tabStore.updateTab(existingDraftTab.id, {
        title: t("chatSidebar.newChat"),
        titleTranslationKey: "shell:chatSidebar.newChat",
        path,
        activeNav: `chat-draft:${draftCode}`,
        initialChatMessage,
      });
      tabStore.setActiveTab(existingDraftTab.id);
      navigate(path);
      return;
    }
    const tabId = tabStore.addTab({
      title: t("chatSidebar.newChat"),
      titleTranslationKey: "shell:chatSidebar.newChat",
      path,
      closable: true,
      activeNav: `chat-draft:${draftCode}`,
      initialChatMessage,
    });
    tabStore.setActiveTab(tabId);
    navigate(path);
  }
  return {
    create: () => create(),
    createForDirectory: (code: string) => create(code),
    createWithMessage: (message: string) => create(undefined, message),
    creating: false,
  };
}
