const fs = require("node:fs");
const path = require("node:path");
const entrySceneCss = fs.readFileSync(path.join(__dirname, "entry-scene.css"), "utf8");
const { startupArtwork } = require("./startup-art.cjs");
const {
  DEFAULT_STARTUP_LOCALE,
  STARTUP_MESSAGES,
  normalizeStartupLocale,
  translateStartupMessage,
} = require("./startup-i18n.cjs");

const escape = (value) =>
  String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");

const escapeAttr = (value) =>
  escape(value).replace(/"/g, "&quot;");

// Keep these boot-time colors aligned with the built-in default skin. The
// standalone data URL cannot load the frontend's theme assets before startup.
const startupPalettes = {
  light: { background: "#f0f0f6", foreground: "#1f2329", muted: "#626773", primary: "#5861a6", tint: "#5b66cf", outline: "#e2e5eb" },
  "matrix-dark": { background: "#17181d", foreground: "#eceef2", muted: "#a0a6b3", primary: "#a1aaff", tint: "#a1aaff", outline: "#333740" }
};

function startupPalette(theme) {
  return startupPalettes[theme === "light" ? "light" : "matrix-dark"];
}

function paletteVariables(palette) {
  return Object.entries(palette).map(([key, value]) => `--${key}:${value};`).join("");
}

function startupDetails(initialNextIndex, initialLocale, defaultLocale, messages) {
  const details = document.querySelector("details");
  const trigger = details.querySelector("summary");
  const logNode = document.getElementById("tron-startup-logs");
  const copyBtn = document.getElementById("tron-copy-logs");
  const messageNode = document.getElementById("tron-startup-message");
  const localeButtons = Array.from(document.querySelectorAll("[data-locale-option]"));
  let nextIndex = initialNextIndex;
  let currentLocale = messages[initialLocale] ? initialLocale : defaultLocale;
  let copyTimer = null;

  const t = (key, params = {}) => {
    const dict = messages[currentLocale] || messages[defaultLocale];
    const fallback = messages[defaultLocale] || {};
    const template = dict[key] ?? fallback[key] ?? key;
    return String(template).replace(/\{\{(\w+)\}\}/g, (_, name) =>
      Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : ""
    );
  };

  const applyLocale = (nextLocale) => {
    if (!messages[nextLocale]) return;
    currentLocale = nextLocale;
    document.documentElement.lang = nextLocale;
    document.title = t("startup.pageTitle");

    for (const el of document.querySelectorAll("[data-i18n]")) {
      el.textContent = t(el.dataset.i18n);
    }
    for (const el of document.querySelectorAll("[data-i18n-aria-label]")) {
      el.setAttribute("aria-label", t(el.dataset.i18nAriaLabel));
    }
    for (const el of document.querySelectorAll("[data-i18n-title]")) {
      el.setAttribute("title", t(el.dataset.i18nTitle));
    }
    if (messageNode && messageNode.dataset.i18nKey) {
      let params = {};
      try {
        params = messageNode.dataset.i18nParams ? JSON.parse(messageNode.dataset.i18nParams) : {};
      } catch {
        params = {};
      }
      messageNode.textContent = t(messageNode.dataset.i18nKey, params);
    }
    if (logNode && logNode.dataset.empty === "1") {
      logNode.textContent = t("startup.logs.empty");
    }
    if (copyBtn) {
      if (copyTimer) {
        clearTimeout(copyTimer);
        copyTimer = null;
      }
      copyBtn.textContent = t("startup.logs.copy");
    }
    for (const btn of localeButtons) {
      const active = btn.dataset.localeOption === nextLocale;
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      btn.classList.toggle("active", active);
    }
  };

  for (const btn of localeButtons) {
    btn.addEventListener("click", () => {
      const nextLocale = btn.dataset.localeOption;
      if (!nextLocale || nextLocale === currentLocale) return;
      applyLocale(nextLocale);
      window.tronStartup?.setLocale?.(nextLocale);
    });
  }

  if (logNode) {
    logNode.scrollTop = logNode.scrollHeight;
  }

  window.__appendTronStartupLog = (index, line) => {
    if (!logNode || typeof index !== "number" || index < nextIndex) return;
    const nearBottom = logNode.scrollHeight - logNode.scrollTop - logNode.clientHeight < 24;
    if (logNode.dataset.empty === "1") {
      logNode.textContent = line;
      delete logNode.dataset.empty;
    } else {
      logNode.textContent = `${logNode.textContent}\n${line}`;
    }
    nextIndex = index + 1;
    if (nearBottom) logNode.scrollTop = logNode.scrollHeight;
  };

  if (copyBtn && logNode) {
    copyBtn.addEventListener("click", async () => {
      const text = logNode.dataset.empty === "1" ? "" : logNode.textContent || "";
      if (!text) return;
      try {
        await navigator.clipboard.writeText(text);
      } catch {
        const range = document.createRange();
        range.selectNodeContents(logNode);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
        document.execCommand("copy");
        selection?.removeAllRanges();
      }
      copyBtn.textContent = t("startup.logs.copied");
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copyTimer = null;
        copyBtn.textContent = t("startup.logs.copy");
      }, 1500);
    });
  }

  document.addEventListener("pointerdown", (event) => {
    if (details.open && !details.contains(event.target)) details.open = false;
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && details.open) {
      details.open = false;
      trigger.focus();
    }
  });
}

function startupPageHtml({
  message = "",
  messageKey = "",
  messageParams = {},
  dataDir,
  logPath,
  logs = [],
  logOffset = 0,
  locale = DEFAULT_STARTUP_LOCALE,
  theme = "light",
  failed = false,
}) {
  const currentLocale = normalizeStartupLocale(locale);
  const t = (key, params = {}) => translateStartupMessage(currentLocale, key, params);
  const initialLogs = Array.isArray(logs) ? logs : [];
  const nextIndex = logOffset + initialLogs.length;
  const statusProgressKey = failed ? "startup.progress.failed" : "startup.progress.loading";
  const statusLabelKey = failed ? "startup.details.failedLabel" : "startup.details.statusLabel";
  const resolvedMessage = messageKey ? t(messageKey, messageParams) : message;
  const messageI18nAttrs = messageKey
    ? ` data-i18n-key="${escapeAttr(messageKey)}" data-i18n-params="${escapeAttr(JSON.stringify(messageParams || {}))}"`
    : "";
  const isEn = currentLocale === "en-US";
  const isZh = currentLocale === "zh-CN";
  return `<!doctype html>
<html lang="${escapeAttr(currentLocale)}">
<head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escape(t("startup.pageTitle"))}</title>
<style>
${entrySceneCss}
:root { ${paletteVariables(startupPalette(theme))} color-scheme:${theme === "light" ? "light" : "dark"}; font-family:Inter,-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif; background:var(--background); color:var(--foreground); }

* { box-sizing:border-box; }
html,body { min-height:100%; margin:0; user-select:none; -webkit-user-select:none; }
body::before { content:""; position:fixed; inset:0 0 auto; height:40px; z-index:2; -webkit-app-region:drag; }
.intro { position:relative; width:fit-content; max-width:100%; }
.tron-entry-progress[data-failed="true"] { animation:none; opacity:.45; background:#d9534f; }
.keychain-notice { display:flex; align-items:center; gap:14px; max-width:440px; margin-top:28px; padding:14px 18px 14px 16px; border-radius:10px; border:1px solid color-mix(in srgb,var(--primary) 24%,var(--outline) 60%); border-left:3px solid var(--primary); background:color-mix(in srgb,var(--background) 62%,var(--primary) 4%); backdrop-filter:blur(16px); -webkit-backdrop-filter:blur(16px); box-shadow:0 8px 30px color-mix(in srgb,var(--foreground) 6%,transparent); animation:appear 700ms 320ms both; }
.keychain-notice svg { width:18px; height:18px; color:var(--primary); flex-shrink:0; opacity:.9; }
.keychain-notice-body { display:grid; gap:3px; min-width:0; }
.keychain-notice-title { margin:0; color:var(--foreground); font-size:13px; font-weight:500; line-height:1.35; }
.keychain-notice-desc { margin:0; color:var(--muted); font-size:11.5px; line-height:1.45; }
.message { color:var(--foreground); font-size:12px; line-height:1.7; max-height:120px; overflow:auto; overflow-wrap:anywhere; white-space:pre-wrap; user-select:text; -webkit-user-select:text; }
.footer { display:flex; align-items:center; justify-content:space-between; gap:16px; margin-top:auto; padding-top:90px; animation:appear 900ms 550ms both; }
.lang-switch { display:inline-flex; align-items:center; gap:2px; padding:2px; border-radius:999px; border:1px solid color-mix(in srgb,var(--outline) 65%,transparent); background:color-mix(in srgb,var(--background) 70%,transparent); backdrop-filter:blur(12px); -webkit-backdrop-filter:blur(12px); }
.lang-btn { appearance:none; border:0; background:transparent; color:var(--muted); font:inherit; font-size:11px; line-height:1; height:22px; padding:0 9px; border-radius:999px; cursor:pointer; transition:color 180ms,background 180ms; }
.lang-btn:hover { color:var(--foreground); }
.lang-btn.active { color:var(--primary); background:color-mix(in srgb,var(--primary) 12%,transparent); font-weight:500; }
.lang-btn:focus-visible { outline:2px solid var(--primary); outline-offset:2px; }
details { position:relative; width:fit-content; color:var(--muted); font-size:11px; }
summary { display:inline-flex; align-items:center; gap:6px; height:28px; padding:0 10px 0 6px; margin-left:-6px; border-radius:999px; cursor:pointer; list-style:none; transition:color 180ms,background 180ms; }
summary::-webkit-details-marker { display:none; }
summary svg { width:16px; height:16px; opacity:.65; transition:opacity 180ms; flex-shrink:0; }
summary:hover,details[open] summary { color:var(--primary); background:color-mix(in srgb,var(--primary) 7%,transparent); }
summary:hover svg,details[open] summary svg { opacity:1; }
summary:focus-visible { outline:2px solid var(--primary); outline-offset:4px; }
.meta { position:absolute; bottom:calc(100% + 12px); left:0; width:min(580px,calc(100vw - 48px)); max-height:calc(100svh - 112px); padding:20px 22px; display:grid; gap:14px; overflow:auto; border:1px solid color-mix(in srgb,var(--outline) 65%,transparent); border-radius:12px; background:color-mix(in srgb,var(--background) 92%,transparent); backdrop-filter:blur(20px); box-shadow:0 12px 40px #00000014; }
details[open] .meta { animation:appear 180ms both; }
.meta-title { margin:0; color:var(--foreground); font-size:12px; font-weight:600; }
.meta-label { display:flex; align-items:center; justify-content:space-between; margin-bottom:6px; font-size:10px; }
.copy-btn { border:1px solid color-mix(in srgb,var(--outline) 80%,transparent); background:transparent; color:var(--muted); border-radius:6px; padding:2px 8px; font-size:10px; cursor:pointer; transition:color 150ms,border-color 150ms; }
.copy-btn:hover { color:var(--foreground); border-color:var(--primary); }
code { font-family:ui-monospace,SFMono-Regular,Consolas,monospace; font-size:11px; line-height:1.6; overflow-wrap:anywhere; color:var(--foreground); user-select:text; }
.logs { margin:0; padding:10px 12px; max-height:220px; overflow:auto; border-radius:8px; border:1px solid color-mix(in srgb,var(--outline) 65%,transparent); background:color-mix(in srgb,var(--outline) 18%,transparent); font-family:ui-monospace,SFMono-Regular,Consolas,monospace; font-size:11px; line-height:1.5; white-space:pre-wrap; overflow-wrap:anywhere; color:var(--foreground); user-select:text; }
@keyframes appear { from { opacity:0; transform:translateY(8px); } to { opacity:1; transform:translateY(0); } }
@media(max-height:560px) and (min-width:481px) { .footer { padding-top:48px; } }
@media(prefers-reduced-motion:reduce) { *,*::before,*::after { animation:none !important; transition:none !important; } }
</style></head>
<body class="tron-entry-scene">
<div class="tron-entry-atmosphere" aria-hidden="true"><canvas class="tron-entry-weave"></canvas></div>
<main class="startup tron-entry-layout">
<section class="intro">
<h1 class="tron-entry-brand" aria-label="${escapeAttr(t("startup.pageTitle"))}"><span aria-hidden="true">TRON</span><span aria-hidden="true">Harness</span></h1>
<div class="tron-entry-progress"${failed ? ' data-failed="true"' : ""} role="status" data-i18n-aria-label="${statusProgressKey}" aria-label="${escapeAttr(t(statusProgressKey))}"></div>
${failed ? "" : `<aside class="keychain-notice" role="note" data-i18n-aria-label="startup.keychain.title" aria-label="${escapeAttr(t("startup.keychain.title"))}"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="11" width="16" height="10" rx="2.5"/><path d="M8 11V7.5a4 4 0 0 1 8 0V11"/></svg><div class="keychain-notice-body"><p class="keychain-notice-title" data-i18n="startup.keychain.title">${escape(t("startup.keychain.title"))}</p><p class="keychain-notice-desc" data-i18n="startup.keychain.description">${escape(t("startup.keychain.description"))}</p></div></aside>`}
</section>
<div class="footer">
<details${failed ? " open" : ""}><summary data-i18n-aria-label="startup.logs.trigger" data-i18n-title="startup.logs.triggerTitle" aria-label="${escapeAttr(t("startup.logs.trigger"))}" title="${escapeAttr(t("startup.logs.triggerTitle"))}"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.2v.2"/></svg><span data-i18n="startup.logs.trigger">${escape(t("startup.logs.trigger"))}</span></summary><div class="meta" role="region" data-i18n-aria-label="startup.details.title" aria-label="${escapeAttr(t("startup.details.title"))}">
<p class="meta-title" data-i18n="startup.details.title">${escape(t("startup.details.title"))}</p>
<div><div class="meta-label"><span data-i18n="${statusLabelKey}">${escape(t(statusLabelKey))}</span></div><div id="tron-startup-message" class="message" role="${failed ? "alert" : "status"}"${messageI18nAttrs}>${escape(resolvedMessage)}</div></div>
<div><div class="meta-label"><span data-i18n="startup.details.liveLogs">${escape(t("startup.details.liveLogs"))}</span><button type="button" id="tron-copy-logs" class="copy-btn" data-i18n="startup.logs.copy">${escape(t("startup.logs.copy"))}</button></div><pre id="tron-startup-logs" class="logs"${initialLogs.length === 0 ? ' data-empty="1"' : ""}>${initialLogs.length > 0 ? escape(initialLogs.join("\n")) : escape(t("startup.logs.empty"))}</pre></div>
<div><div class="meta-label"><span data-i18n="startup.details.dataDir">${escape(t("startup.details.dataDir"))}</span></div><code>${escape(dataDir)}</code></div>
<div><div class="meta-label"><span data-i18n="startup.details.logFile">${escape(t("startup.details.logFile"))}</span></div><code>${escape(logPath)}</code></div>
</div></details>
<div class="lang-switch" role="group" data-i18n-aria-label="startup.language.groupLabel" aria-label="${escapeAttr(t("startup.language.groupLabel"))}">
<button type="button" class="lang-btn${isEn ? " active" : ""}" data-locale-option="en-US" aria-pressed="${isEn ? "true" : "false"}" data-i18n="startup.language.en-US" data-i18n-aria-label="startup.language.en-US.aria" aria-label="${escapeAttr(t("startup.language.en-US.aria"))}">${escape(t("startup.language.en-US"))}</button>
<button type="button" class="lang-btn${isZh ? " active" : ""}" data-locale-option="zh-CN" aria-pressed="${isZh ? "true" : "false"}" data-i18n="startup.language.zh-CN" data-i18n-aria-label="startup.language.zh-CN.aria" aria-label="${escapeAttr(t("startup.language.zh-CN.aria"))}">${escape(t("startup.language.zh-CN"))}</button>
</div>
</div></main>
<script>(${startupArtwork.toString()})(document.querySelector(".tron-entry-weave"));(${startupDetails.toString()})(${JSON.stringify(nextIndex)}, ${JSON.stringify(currentLocale)}, ${JSON.stringify(DEFAULT_STARTUP_LOCALE)}, ${JSON.stringify(STARTUP_MESSAGES)});</script>
</body></html>`;
}
module.exports = { startupPageHtml, startupPalette };
