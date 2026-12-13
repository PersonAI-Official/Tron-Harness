const path = require("node:path");

module.exports = {
  APP_ID: "com.tron.desktop",
  STARTUP_ARG: "--tron-startup",
  STARTUP_READY_TIMEOUT_MS: 5000,
  ICON_PATH: path.resolve(__dirname, "..", "assets", process.platform === "darwin" ? "tron-macos.png" : "tron.png")
};
