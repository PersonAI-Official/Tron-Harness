const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("tronStartup", {
  setLocale(locale) {
    if (locale === "en-US" || locale === "zh-CN") {
      ipcRenderer.send("tron-startup:locale", locale);
    }
  },
});
