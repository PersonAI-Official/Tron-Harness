import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { useToast } from "@/components/ui/toast";
import { useLocalProfile } from "@/store/profileStore";
import {
  dismissSessionImportOnboarding,
  fetchSessionImportOnboardingStatus,
  type DetectedSourceSummary,
} from "@/domain/session-import/api/sessionImportApi";
import { SessionImportWizardDialog } from "@/domain/session-import/components/SessionImportWizardDialog";

function readPromptState(userKey: string): "open" | "closed" | null {
  if (!userKey || typeof window === "undefined") return null;
  try {
    const value = window.sessionStorage.getItem(`tron.session-import.onboarding:${userKey}`);
    return value === "open" || value === "closed" ? value : null;
  } catch {
    return null;
  }
}

function writePromptState(userKey: string, value: "open" | "closed") {
  if (!userKey || typeof window === "undefined") return;
  try {
    window.sessionStorage.setItem(`tron.session-import.onboarding:${userKey}`, value);
  } catch {
    // Storage may be unavailable in restricted browser contexts.
  }
}

export function SessionImportOnboardingPrompt({ enabled }: { enabled: boolean }) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const { session } = useLocalProfile();
  const userKey = session?.user?.userCode || session?.user?.username || "";

  const checkedUserRef = useRef("");
  const [open, setOpen] = useState(() => readPromptState(userKey) === "open");
  const [detectedSources, setDetectedSources] = useState<DetectedSourceSummary[]>([]);

  useEffect(() => {
    if (!enabled || !userKey || checkedUserRef.current === userKey) return;

    const savedState = readPromptState(userKey);
    if (savedState) {
      checkedUserRef.current = userKey;
      setOpen(savedState === "open");
      return;
    }

    const controller = new AbortController();
    void fetchSessionImportOnboardingStatus(controller.signal)
      .then((status) => {
        if (controller.signal.aborted) return;
        checkedUserRef.current = userKey;
        if (status.shouldPrompt) {
          setDetectedSources(status.detectedSources ?? []);
          writePromptState(userKey, "open");
          setOpen(true);
        }
      })
      .catch(() => {
        // Non-blocking onboarding check: silently ignore transient errors.
      });

    return () => controller.abort();
  }, [enabled, userKey]);

  const handleDismissOnboarding = useCallback(async () => {
    try {
      await dismissSessionImportOnboarding({ action: "DISMISS" });
    } catch {
      // Ignore dismiss persistence errors so closing the modal never blocks the user.
    }
    toast.info(t("sessionImport.dismissedToast"));
  }, [t, toast]);

  return (
    <SessionImportWizardDialog
      open={open}
      onOpenChange={(nextOpen) => {
        writePromptState(userKey, nextOpen ? "open" : "closed");
        setOpen(nextOpen);
      }}
      mode="onboarding"
      initialDetectedSources={detectedSources}
      onDismissOnboarding={handleDismissOnboarding}
    />
  );
}
