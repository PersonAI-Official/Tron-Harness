import { create } from "zustand";
import { fetchBootstrapProfileStatus } from "@/domain/profile/api";
import { useTimeZoneStore } from "@/shared/lib/userTimeZone";

interface ProfileState {
  status: "checking" | "ready" | "failed";
  session: { user: { userCode: string; username: string; displayName: string; avatarUrl: string | null } } | null;
  initialize: () => Promise<void>;
}

export const useProfileStore = create<ProfileState>((set) => ({
  session: null,
  status: "checking",
  async initialize() {
    set({ status: "checking" });
    try {
      const { activeProfile, timeZone } = await fetchBootstrapProfileStatus();
      useTimeZoneStore.getState().setTimeZone(timeZone);
      const { profileId, displayName, avatarUrl } = activeProfile;
      set({ status: "ready", session: { user: { userCode: profileId, displayName, username: displayName, avatarUrl } } });
    } catch {
      set({ status: "failed", session: null });
    }
  },
}));

export function useLocalProfile() {
  const session = useProfileStore((state) => state.session);
  const status = useProfileStore((state) => state.status);
  return { session, status };
}
