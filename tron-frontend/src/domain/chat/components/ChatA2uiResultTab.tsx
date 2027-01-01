import { ChatA2uiResultPanel } from "@personai/agent-ui-chat-react";
import { LayoutPanelLeft } from "lucide-react";
import { useTranslation } from "react-i18next";

import { useA2uiResultBridge } from "@/domain/chat/a2ui/resultBridge";

export function ChatA2uiResultTab({ sessionCode }: { sessionCode: string }) {
  const { t } = useTranslation("pages");
  const view = useA2uiResultBridge((state) => state.views[sessionCode]);

  if (!view?.surface) {
    return (
      <div className="flex h-full min-h-40 flex-col items-center justify-center gap-2 px-6 text-center text-sm text-[var(--color-on-surface-variant)]">
        <LayoutPanelLeft className="size-6 opacity-60" aria-hidden="true" />
        <span>{t("chat.a2uiResult.empty")}</span>
      </div>
    );
  }

  return (
    <div className="h-full overflow-y-auto px-4 py-3">
      <ChatA2uiResultPanel
        session={view.session}
        surface={view.surface}
        dispatchAction={view.dispatchAction}
        busy={view.busy}
      />
    </div>
  );
}
