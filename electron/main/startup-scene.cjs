const path = require("node:path");
const { readStartupColorMode, saveStartupColorMode, startupTheme } = require("./startup-theme.cjs");
const { SUPPORTED_STARTUP_LOCALES, readStartupLocale, saveStartupLocale } = require("./startup-i18n.cjs");
const { startupPalette } = require("./startup-page.cjs");
const { STARTUP_READY_TIMEOUT_MS } = require("./desktop-constants.cjs");

// Presentation only: retain the live startup scene while the main document loads.
function createStartupScene({ app, window, WebContentsView, ipcMain, nativeTheme, onBeforeInput }) {
  let colorMode = readStartupColorMode(app);
  let locale = readStartupLocale(app);
  let view = null;
  let fallbackTimer = null;
  let disposeTimer = null;
  let pendingDisposeView = null;
  let repaintTimer = null;
  let throttlingDisabled = false;
  const restoreThrottling = () => {
    if (!throttlingDisabled) return;
    throttlingDisabled = false;
    if (!window.isDestroyed() && !window.webContents.isDestroyed()) {
      window.webContents.setBackgroundThrottling(true);
    }
  };
  const closePendingView = () => {
    if (disposeTimer) clearTimeout(disposeTimer);
    disposeTimer = null;
    const target = pendingDisposeView;
    pendingDisposeView = null;
    if (target && !target.webContents.isDestroyed()) target.webContents.close();
  };
  const syncWindowTheme = () => {
    const theme = startupTheme(colorMode, nativeTheme);
    const palette = startupPalette(theme);
    if (view && !view.webContents.isDestroyed()) {
      const variables = Object.entries(palette);
      void view.webContents.executeJavaScript(`(() => { for (const [key, value] of ${JSON.stringify(variables)}) document.documentElement.style.setProperty("--" + key, value); document.documentElement.style.colorScheme = ${JSON.stringify(theme === "light" ? "light" : "dark")}; })()`).catch(() => {});
    }
    window.setBackgroundColor(palette.background);
    view?.setBackgroundColor(palette.background);
  };
  syncWindowTheme();
  const resize = () => {
    const [width, height] = window.getContentSize();
    view?.setBounds({ x: 0, y: 0, width, height });
  };
  const dismiss = ({ immediate = false } = {}) => {
    if (fallbackTimer) clearTimeout(fallbackTimer);
    fallbackTimer = null;
    if (repaintTimer) clearTimeout(repaintTimer);
    repaintTimer = null;
    restoreThrottling();
    if (!view) {
      if (immediate) closePendingView();
      return;
    }
    const dismissedView = view;
    view = null;
    dismissedView.setVisible(false);
    if (!window.isDestroyed()) window.contentView.removeChildView(dismissedView);
    if (immediate) {
      closePendingView();
      if (!dismissedView.webContents.isDestroyed()) dismissedView.webContents.close();
      return;
    }
    closePendingView();
    pendingDisposeView = dismissedView;
    disposeTimer = setTimeout(closePendingView, 150);
    if (!window.isDestroyed()) {
      syncWindowTheme();
      if (!window.webContents.isDestroyed()) {
        if (window.isFocused()) window.webContents.focus();
        window.webContents.invalidate();
        repaintTimer = setTimeout(() => {
          repaintTimer = null;
          if (!window.isDestroyed() && !window.webContents.isDestroyed()) {
            window.webContents.invalidate();
          }
        }, 16);
      }
    }
  };
  const ready = (event) => { if (event.sender === window.webContents) dismiss(); };
  const saveTheme = (event, value) => {
    if (event.sender !== window.webContents || !value || !["light", "matrix-dark"].includes(value.theme)
      || !["light", "dark", "system"].includes(value.colorMode)) return;
    colorMode = value.colorMode;
    saveStartupColorMode(app, colorMode);
    syncWindowTheme();
  };
  const saveAppLocale = (event, value) => {
    if (event.sender !== window.webContents || !SUPPORTED_STARTUP_LOCALES.includes(value)) return;
    locale = value;
    saveStartupLocale(app, value);
  };
  const saveStartupViewLocale = (event, value) => {
    if (!view || event.sender !== view.webContents || !SUPPORTED_STARTUP_LOCALES.includes(value)) return;
    locale = value;
    saveStartupLocale(app, value);
  };
  ipcMain.on("tron-animation:ready", ready);
  ipcMain.on("tron-animation:theme", saveTheme);
  ipcMain.on("tron-animation:locale", saveAppLocale);
  ipcMain.on("tron-startup:locale", saveStartupViewLocale);
  nativeTheme.on("updated", syncWindowTheme);
  window.on("resize", resize);
  window.once("closed", () => {
    dismiss({ immediate: true });
    nativeTheme.removeListener("updated", syncWindowTheme);
    ipcMain.removeListener("tron-animation:ready", ready);
    ipcMain.removeListener("tron-animation:theme", saveTheme);
    ipcMain.removeListener("tron-animation:locale", saveAppLocale);
    ipcMain.removeListener("tron-startup:locale", saveStartupViewLocale);
  });
  return {
    getLocale() {
      return locale;
    },
    async show(html) {
      if (!view) {
        if (!window.isDestroyed() && !window.webContents.isDestroyed()) {
          window.webContents.setBackgroundThrottling(false);
          throttlingDisabled = true;
        }
        view = new WebContentsView({
          webPreferences: {
            sandbox: true,
            contextIsolation: true,
            nodeIntegration: false,
            preload: path.join(__dirname, "../preload/startup-page.cjs"),
          },
        });
        if (onBeforeInput) view.webContents.on("before-input-event", onBeforeInput);
        syncWindowTheme();
        window.contentView.addChildView(view);
        resize();
      }
      await view.webContents.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`);
      syncWindowTheme();
    },
    appendLog(index, line) {
      if (!view || view.webContents.isDestroyed()) return;
      void view.webContents
        .executeJavaScript(`window.__appendTronStartupLog?.(${JSON.stringify(index)}, ${JSON.stringify(line)})`)
        .catch(() => {});
    },
    dismissIfNotReadyAfter(delayMs = STARTUP_READY_TIMEOUT_MS) {
      if (!view || fallbackTimer) return;
      fallbackTimer = setTimeout(dismiss, delayMs);
    },
  };
}

module.exports = { createStartupScene };
