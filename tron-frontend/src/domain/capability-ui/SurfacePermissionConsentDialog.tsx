import { useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

import {
  getCapabilityPermissionLabel,
  registerCapabilityDialogHost,
  resolveCapabilityConfirm,
  resolveCapabilityPermission,
  setCapabilityDialogAutoMount,
  useCapabilityConfirmRequest,
  useCapabilityConsentRequest,
  useCapabilityDialogActive,
} from "./permissionConsent";

let autoMountRoot: Root | null = null;
let autoMountContainer: HTMLElement | null = null;

function mountCapabilityDialogFallback(): void {
  if (typeof document === "undefined" || autoMountRoot) return;
  try {
    const container = document.createElement("div");
    container.dataset.capabilityUiDialogHost = "auto";
    document.body.appendChild(container);
    autoMountRoot = createRoot(container);
    autoMountContainer = container;
    autoMountRoot.render(<SurfacePermissionConsentDialog auto />);
  } catch (error) {
    console.warn("[capability-ui] failed to auto-mount the permission dialog", error);
  }
}

// Lets the bridge open the dialog even when the host has not mounted an
// instance yet. If the host does mount <SurfacePermissionConsentDialog />, the
// fallback steps aside automatically (see useCapabilityDialogActive).
setCapabilityDialogAutoMount(mountCapabilityDialogFallback);

export interface SurfacePermissionConsentDialogProps {
  /** True for the kernel's fallback root; yields to a host-mounted instance. */
  auto?: boolean;
}

/**
 * Native permission consent dialog driven by the kernel store. It is
 * host-theme aware and can be mounted once anywhere in the authenticated
 * shell. The same instance also renders `ctx.ui.confirm` modals.
 */
export function SurfacePermissionConsentDialog({
  auto = false,
}: SurfacePermissionConsentDialogProps) {
  const { t } = useTranslation(["capability", "common"]);
  const active = useCapabilityDialogActive(auto);
  const consent = useCapabilityConsentRequest();
  const confirm = useCapabilityConfirmRequest();

  useEffect(() => registerCapabilityDialogHost(auto), [auto]);

  if (!active) return null;

  if (consent) {
    return (
      <Dialog
        key={`capability-consent-${consent.id}`}
        open
        onOpenChange={(open) => {
          if (!open) resolveCapabilityPermission(consent.id, false);
        }}
      >
        <DialogContent showCloseButton={false} className="sm:max-w-md">
          <DialogHeader className="gap-1.5">
            <DialogTitle>{t("permission.title")}</DialogTitle>
            <DialogDescription>
              {t("permission.description", { pack: consent.packName || consent.packId })}
            </DialogDescription>
          </DialogHeader>
          <div className="flex min-w-0 flex-col gap-1 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container,var(--color-elevated-surface))] px-3 py-2.5">
            <span className="text-sm font-medium">
              {getCapabilityPermissionLabel(consent.permission)}
            </span>
            <code className="break-all text-[11px] opacity-60">{consent.permission}</code>
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => resolveCapabilityPermission(consent.id, false)}
            >
              {t("permission.deny")}
            </Button>
            <Button onClick={() => resolveCapabilityPermission(consent.id, true)}>
              {t("permission.allow")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    );
  }

  if (confirm) {
    return (
      <Dialog
        key={`capability-confirm-${confirm.id}`}
        open
        onOpenChange={(open) => {
          if (!open) resolveCapabilityConfirm(confirm.id, false);
        }}
      >
        <DialogContent showCloseButton={false} className="sm:max-w-md">
          <DialogHeader className="gap-1.5">
            <DialogTitle>
              {confirm.options.title ?? t("confirm.title")}
            </DialogTitle>
            <DialogDescription className="whitespace-pre-wrap">
              {confirm.message}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => resolveCapabilityConfirm(confirm.id, false)}
            >
              {confirm.options.cancelLabel ?? t("common:actions.cancel")}
            </Button>
            <Button onClick={() => resolveCapabilityConfirm(confirm.id, true)}>
              {confirm.options.confirmLabel ?? t("common:actions.confirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    );
  }

  return null;
}

// Keeps the auto-mount container reachable for HMR cleanup without exporting
// a mutable API to hosts.
void autoMountContainer;

export default SurfacePermissionConsentDialog;
