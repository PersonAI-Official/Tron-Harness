// Shell 级跨组件事件：请求在当前激活标签右侧边栏的内置浏览器（PageView）中打开链接。
// detail 为要打开的 URL 字符串。
export const OPEN_CHATS_PAGE_VIEW_EVENT = "tron:open-chats-page-view";

// Composer metrics request the short-term-memory panel for their own session.
export const OPEN_CHAT_CONTEXT_EVENT = "tron:open-chat-context";

// Requests opening/activating the right-panel Canvas tab for a session's latest A2UI result surface.
// detail is the sessionCode string.
export const OPEN_CHAT_A2UI_RESULT_EVENT = "tron:open-chat-a2ui-result";

export const CHAT_SESSIONS_REMOVED_EVENT = "tron:chat-sessions-removed";

export const MODEL_PROVIDERS_UPDATED_EVENT = "tron:model-providers-updated";

export function notifyModelProvidersUpdated() {
  if (typeof window === "undefined") return;
  window.dispatchEvent(new CustomEvent(MODEL_PROVIDERS_UPDATED_EVENT));
}

export interface RemovedChatScope { projectCodes?: string[]; directoryCodes?: string[] }

export function notifyChatSessionsRemoved(sessionCodes: string[], scope: RemovedChatScope = {}) {
  if (!sessionCodes.length && !scope.projectCodes?.length && !scope.directoryCodes?.length) return;
  window.dispatchEvent(new CustomEvent(CHAT_SESSIONS_REMOVED_EVENT, {
    detail: { sessionCodes, ...scope },
  }));
}
