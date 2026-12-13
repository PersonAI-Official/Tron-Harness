const { STARTUP_READY_TIMEOUT_MS } = require("../main/desktop-constants.cjs");

// Observe presentation readiness without changing authentication or navigation.
module.exports = function observeStartupAnimation({ ipcRenderer, window, document }) {
  window.addEventListener("DOMContentLoaded", () => {
    let theme;
    const updateTheme = () => {
      const nextTheme = document.documentElement.dataset.theme;
      const colorMode = document.documentElement.dataset.tronColorMode
        || window.localStorage.getItem("tron.color-mode") || "system";
      const signature = `${nextTheme}:${colorMode}`;
      if (["light", "matrix-dark"].includes(nextTheme) && theme !== signature) {
        theme = signature;
        ipcRenderer.send("tron-animation:theme", { theme: nextTheme, colorMode });
      }
    };
    const themeObserver = new MutationObserver(updateTheme);
    themeObserver.observe(document.documentElement, {
      attributes: true, attributeFilter: ["data-theme", "data-tron-color-mode"],
    });
    updateTheme();

    // Only startup needs subtree observation. Streaming messages must never
    // trigger a theme read or a document-wide readiness check.
    const checkReady = () => {
      if (!document.querySelector("[data-tron-entry-ready]")) return;
      stopWatching();
      // The overlay can occlude the renderer and suspend animation frames.
      // Signal on DOM commit so removing the overlay can unblock the first paint.
      ipcRenderer.send("tron-animation:ready");
    };
    const readyObserver = new MutationObserver(checkReady);
    let timeout;
    function stopWatching() {
      readyObserver.disconnect();
      window.removeEventListener("load", onLoad);
      window.clearTimeout(timeout);
    }
    function onLoad() {
      // Match the startup scene fallback for routes without an entry marker.
      timeout = window.setTimeout(stopWatching, STARTUP_READY_TIMEOUT_MS);
    }
    readyObserver.observe(document.documentElement, {
      subtree: true, childList: true, attributes: true, attributeFilter: ["data-tron-entry-ready"],
    });
    window.addEventListener("load", onLoad, { once: true });
    checkReady();
    window.addEventListener("pagehide", () => {
      stopWatching();
      themeObserver.disconnect();
    }, { once: true });
  }, { once: true });
};
