import { DesktopBridge } from "./DesktopBridge";

/**
 * Opens an absolute http(s) URL in the user's browser. On desktop the system
 * browser is preferred; otherwise a new tab is opened with its opener severed.
 * Returns false when the popup was blocked or the URL is not http(s).
 */
export async function openExternalUrlInSystemBrowser(url: string): Promise<boolean> {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }
  if (
    (parsed.protocol !== "https:" && parsed.protocol !== "http:") ||
    parsed.username ||
    parsed.password
  ) {
    return false;
  }

  const desktopBridge = new DesktopBridge();
  if (desktopBridge.isDesktop()) {
    try {
      const result = await desktopBridge.openTargetPage({ mode: "browser", url: parsed.toString() });
      if (result.opened) return true;
    } catch {
      // Fall through to the browser popup.
    }
  }

  // `window.open(..., "noopener")` returns null even on success, so the opener
  // is severed manually to keep blocked-popup detection meaningful.
  const popup = window.open(parsed.toString(), "_blank");
  if (popup) {
    popup.opener = null;
    return true;
  }
  return false;
}
