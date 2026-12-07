import { useEffect, useState } from "react";
import { Minimize2, Minus, Square, X } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import {
  DesktopBridge,
  type DesktopWindowChromeState,
} from "@/shared/desktop/DesktopBridge";

const desktopBridge = new DesktopBridge();

function RestoreWindowIcon() {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.25"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M4 3.5V2.25A.75.75 0 0 1 4.75 1.5h5A.75.75 0 0 1 10.5 2.25v5a.75.75 0 0 1-.75.75H8.5" />
      <rect x="1.5" y="4" width="6.5" height="6.5" rx="0.75" />
    </svg>
  );
}

function readInitialChromeState(): DesktopWindowChromeState {
  if (typeof document === "undefined") {
    return { fullscreen: false, maximized: false };
  }
  const { tronWindowFullscreen, tronWindowMaximized } = document.documentElement.dataset;
  return {
    fullscreen: tronWindowFullscreen === "true",
    maximized: tronWindowMaximized === "true",
  };
}

export function DesktopWindowControls() {
  const { t } = useTranslation("shell");
  const platform = desktopBridge.desktopPlatform();
  const enabled = desktopBridge.isElectron() && (platform === "win32" || platform === "linux");

  const [chromeState, setChromeState] = useState<DesktopWindowChromeState>(readInitialChromeState);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);

  useEffect(() => {
    if (!enabled) return undefined;

    let active = true;
    void desktopBridge.getWindowChromeState().then((nextState) => {
      if (active) setChromeState(nextState);
    }).catch(() => {});

    const unsubscribe = desktopBridge.onWindowChromeChange((nextState) => {
      setChromeState(nextState);
    });
    const resetHover = () => setHovered(false);
    const onDocumentMouseMove = (event: MouseEvent) => {
      if (event.clientX >= window.innerWidth - 44 && event.clientY <= 48) {
        setHovered(true);
      }
    };
    window.addEventListener("blur", resetHover);
    document.addEventListener("mouseleave", resetHover);
    document.addEventListener("mousemove", onDocumentMouseMove, { passive: true });

    return () => {
      active = false;
      unsubscribe();
      window.removeEventListener("blur", resetHover);
      document.removeEventListener("mouseleave", resetHover);
      document.removeEventListener("mousemove", onDocumentMouseMove);
    };
  }, [enabled]);

  if (!enabled) return null;

  const visible = hovered || focused;
  const maximizeLabel = chromeState.fullscreen
    ? t("aria.windowExitFullscreen")
    : chromeState.maximized
      ? t("aria.windowRestore")
      : t("aria.windowMaximize");

  return (
    <div
      className="tron-window-controls"
      data-visible={visible ? "true" : "false"}
      role="group"
      aria-label={t("aria.windowControls")}
      onMouseEnter={() => setHovered(true)}
      onPointerEnter={() => setHovered(true)}
      onMouseMove={() => {
        if (!hovered) setHovered(true);
      }}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          setFocused(false);
        }
      }}
    >
      <div className="tron-window-controls-pill">
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="tron-window-control-btn"
                aria-label={t("aria.windowMinimize")}
                onClick={() => {
                  setHovered(false);
                  void desktopBridge.minimizeWindow();
                }}
              >
                <Minus size={14} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent side="bottom" sideOffset={8}>
            {t("aria.windowMinimize")}
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="tron-window-control-btn"
                aria-label={maximizeLabel}
                onClick={() => {
                  void desktopBridge.toggleMaximizeWindow().then((maximized) => {
                    setChromeState((current) => ({
                      ...current,
                      fullscreen: current.fullscreen ? false : current.fullscreen,
                      maximized,
                    }));
                  });
                }}
              >
                {chromeState.fullscreen ? (
                  <Minimize2 size={13} aria-hidden="true" />
                ) : chromeState.maximized ? (
                  <RestoreWindowIcon />
                ) : (
                  <Square size={12} aria-hidden="true" />
                )}
              </Button>
            }
          />
          <TooltipContent side="bottom" sideOffset={8}>
            {maximizeLabel}
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="tron-window-control-btn tron-window-control-btn-close"
                aria-label={t("aria.windowClose")}
                onClick={() => {
                  setHovered(false);
                  void desktopBridge.closeWindow();
                }}
              >
                <X size={14} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent side="bottom" sideOffset={8}>
            {t("aria.windowClose")}
          </TooltipContent>
        </Tooltip>
      </div>
    </div>
  );
}
