import { create } from "zustand";

const agreementKey = "tron.profile-agreement.user";

export function restoreProfileAgreement(userCode: string) {
  try {
    if (userCode && sessionStorage.getItem(agreementKey) === userCode) {
      useProfileAgreementStore.getState().setChecked(true);
    }
  } catch { /* Storage may be unavailable. */ }
}

export function rememberProfileAgreement(userCode: string) {
  try {
    sessionStorage.setItem(agreementKey, userCode);
  } catch { /* Keep the in-memory agreement when storage is unavailable. */ }
}

interface ProfileAgreementState {
  checked: boolean;
  setChecked: (checked: boolean) => void;
}

// Consent lasts only for this app session; opening the sign-in page resets it.
export const useProfileAgreementStore = create<ProfileAgreementState>((set) => ({
  checked: false,
  setChecked: (checked) => {
    if (!checked) {
      try { sessionStorage.removeItem(agreementKey); } catch { /* Storage may be unavailable. */ }
    }
    set({ checked });
  },
}));
