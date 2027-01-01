import type { ChatA2uiResultView } from "@personai/agent-ui-chat-core";
import { create } from "zustand";

interface A2uiResultBridgeState {
  views: Record<string, ChatA2uiResultView | undefined>;
  setView: (sessionCode: string, view: ChatA2uiResultView | null) => void;
  clearSession: (sessionCode: string) => void;
}

export const useA2uiResultBridge = create<A2uiResultBridgeState>((set) => ({
  views: {},
  setView: (sessionCode, view) =>
    set((state) => {
      if (!sessionCode) return state;
      if (!view) {
        if (!(sessionCode in state.views)) return state;
        const next = { ...state.views };
        delete next[sessionCode];
        return { views: next };
      }
      return {
        views: {
          ...state.views,
          [sessionCode]: view,
        },
      };
    }),
  clearSession: (sessionCode) =>
    set((state) => {
      if (!sessionCode || !(sessionCode in state.views)) return state;
      const next = { ...state.views };
      delete next[sessionCode];
      return { views: next };
    }),
}));
