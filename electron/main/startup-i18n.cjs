const fs = require("node:fs");
const path = require("node:path");

const DEFAULT_STARTUP_LOCALE = "en-US";
const SUPPORTED_STARTUP_LOCALES = ["en-US", "zh-CN"];
const localeSet = new Set(SUPPORTED_STARTUP_LOCALES);
const preferencePath = (app) => path.join(app.getPath("userData"), "startup-locale.json");

const STARTUP_MESSAGES = {
  "en-US": {
    "startup.pageTitle": "TRON Harness",
    "startup.progress.loading": "Loading",
    "startup.progress.failed": "Startup failed",
    "startup.status.startingLocal": "Starting local services…",
    "startup.status.connectingWsl": "Connecting to WSL: {{distribution}}",
    "startup.status.failedDetail": "Backend failed to start. {{error}}\nLogs: {{logPath}}",
    "startup.keychain.title": "System Keychain Authorization Required",
    "startup.keychain.description": "Please allow access in the system prompt to securely load your credentials.",
    "startup.logs.trigger": "Startup logs",
    "startup.logs.triggerTitle": "View startup logs",
    "startup.details.title": "Startup details",
    "startup.details.statusLabel": "Startup status",
    "startup.details.failedLabel": "Startup failed",
    "startup.details.liveLogs": "Live logs",
    "startup.logs.copy": "Copy",
    "startup.logs.copied": "Copied",
    "startup.logs.empty": "Waiting for startup logs…",
    "startup.details.dataDir": "Data directory",
    "startup.details.logFile": "Log file",
    "startup.language.groupLabel": "Language",
    "startup.language.en-US": "EN",
    "startup.language.zh-CN": "中文",
    "startup.language.en-US.aria": "Switch language to English",
    "startup.language.zh-CN.aria": "Switch language to Simplified Chinese",
    "startup.storage.optimizing": "Optimizing local data",
    "startup.wsl.chooseTitle": "Choose backend environment",
    "startup.wsl.chooseDetail": "WSL mode downloads the Linux backend, installs runtime dependencies and stores data in the selected distribution. Requires Ubuntu 24.04+ or Debian 13+. Switching restarts Tron and stops active tasks. Existing data stays in its original environment.",
    "startup.wsl.localButton": "Local",
    "startup.wsl.cancelButton": "Cancel",
    "startup.errorDialog.message": "Could not connect to backend",
    "startup.errorDialog.chooseEnvironment": "Choose environment",
    "startup.errorDialog.retry": "Retry",
    "startup.errorDialog.quit": "Quit",
  },
  "zh-CN": {
    "startup.pageTitle": "TRON Harness",
    "startup.progress.loading": "正在加载",
    "startup.progress.failed": "启动失败",
    "startup.status.startingLocal": "正在启动本地服务…",
    "startup.status.connectingWsl": "正在连接 WSL：{{distribution}}",
    "startup.status.failedDetail": "后端启动失败。{{error}}\n日志：{{logPath}}",
    "startup.keychain.title": "需要授权系统密钥管理",
    "startup.keychain.description": "请在系统弹窗中允许访问，以安全加载你的凭据。",
    "startup.logs.trigger": "启动日志",
    "startup.logs.triggerTitle": "查看启动日志",
    "startup.details.title": "启动详情",
    "startup.details.statusLabel": "启动状态",
    "startup.details.failedLabel": "启动失败",
    "startup.details.liveLogs": "实时日志",
    "startup.logs.copy": "复制日志",
    "startup.logs.copied": "已复制",
    "startup.logs.empty": "正在等待启动日志输出…",
    "startup.details.dataDir": "数据目录",
    "startup.details.logFile": "日志文件",
    "startup.language.groupLabel": "语言",
    "startup.language.en-US": "EN",
    "startup.language.zh-CN": "中文",
    "startup.language.en-US.aria": "切换语言为英文",
    "startup.language.zh-CN.aria": "切换语言为简体中文",
    "startup.storage.optimizing": "正在优化本地数据",
    "startup.wsl.chooseTitle": "选择后端环境",
    "startup.wsl.chooseDetail": "WSL 模式会下载 Linux 后端，安装运行依赖，并将数据保存在所选发行版内。支持 Ubuntu 24.04+、Debian 13+。切换会重启 Tron，正在运行的任务会停止，已有数据保留在原环境。",
    "startup.wsl.localButton": "本机",
    "startup.wsl.cancelButton": "取消",
    "startup.errorDialog.message": "无法连接后端",
    "startup.errorDialog.chooseEnvironment": "选择后端环境",
    "startup.errorDialog.retry": "重试",
    "startup.errorDialog.quit": "退出",
  },
};

function normalizeStartupLocale(value) {
  if (typeof value !== "string") return DEFAULT_STARTUP_LOCALE;
  const trimmed = value.trim();
  if (localeSet.has(trimmed)) return trimmed;
  return DEFAULT_STARTUP_LOCALE;
}

function readStartupLocale(app) {
  try {
    const raw = JSON.parse(fs.readFileSync(preferencePath(app), "utf8")).locale;
    return normalizeStartupLocale(raw);
  } catch {
    return DEFAULT_STARTUP_LOCALE;
  }
}

function saveStartupLocale(app, locale) {
  if (!localeSet.has(locale)) return;
  try {
    fs.writeFileSync(preferencePath(app), JSON.stringify({ locale }));
  } catch (error) {
    console.warn("Could not persist startup locale:", error.message);
  }
}

function translateStartupMessage(locale, key, params = {}) {
  const normalized = normalizeStartupLocale(locale);
  const dict = STARTUP_MESSAGES[normalized] || STARTUP_MESSAGES[DEFAULT_STARTUP_LOCALE];
  const fallback = STARTUP_MESSAGES[DEFAULT_STARTUP_LOCALE];
  const template = dict[key] ?? fallback[key] ?? key;
  return String(template).replace(/\{\{(\w+)\}\}/g, (_, name) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : ""
  );
}

module.exports = {
  DEFAULT_STARTUP_LOCALE,
  SUPPORTED_STARTUP_LOCALES,
  STARTUP_MESSAGES,
  normalizeStartupLocale,
  readStartupLocale,
  saveStartupLocale,
  translateStartupMessage,
};
