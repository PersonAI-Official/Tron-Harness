import type { CapabilityIframeBundle } from "./types";

export interface CapabilityIframeDocument {
  html: string;
  dispose: () => void;
}

const ASSET_TYPES: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  ico: "image/x-icon",
  woff: "font/woff",
  woff2: "font/woff2",
  ttf: "font/ttf",
  otf: "font/otf",
};

/**
 * The bootstrap exposed inside the sandboxed iframe as `window.tronPage`.
 * It only speaks MessageChannel RPC to the host `CapabilityIframePage`; no
 * network access is possible from inside (CSP `connect-src 'none'`).
 *
 * Kept as a plain JS template without backticks so it can be inlined verbatim
 * after JSON substitution of the instance id.
 */
const PAGE_BRIDGE_SOURCE = String.raw`(() => {
  const instance = __CAPABILITY_PAGE_INSTANCE__;
  let connected = false;
  let channel = null;
  let failed = false;
  let ready = false;
  let context;
  const contextListeners = new Set();
  const pending = new Map();
  const outboundQueue = [];
  const connectWaiters = [];
  let nextId = 1;

  const abortError = () => new DOMException("The operation was aborted.", "AbortError");

  // P1-22: only exceptions raised before the handshake count as a failed
  // startup. After the ready message, runtime errors/rejections are logged
  // but must not destroy an already-running page (e.g. a denied permission
  // dialog).
  const reportError = (event) => {
    if (ready) {
      try {
        const detail = event && typeof event === "object"
          ? ((event.reason !== undefined && event.reason) || (event.error !== undefined && event.error) || event.message || event)
          : event;
        console.error("[tron-page] unhandled error after ready", detail);
      } catch (error) {}
      return;
    }
    failed = true;
    try { channel && channel.postMessage({ type: "error" }); } catch (error) {}
  };
  window.addEventListener("error", reportError);
  window.addEventListener("unhandledrejection", reportError);

  const toError = (payload) => {
    const info = payload && typeof payload === "object"
      ? payload
      : { message: String(payload == null ? "Request failed" : payload) };
    const error = new Error(typeof info.message === "string" ? info.message : "Request failed");
    if (typeof info.name === "string") error.name = info.name;
    if (info.code !== undefined) error.code = info.code;
    if (info.status !== undefined) error.status = info.status;
    if (info.data !== undefined) error.data = info.data;
    if (info.permission !== undefined) error.permission = info.permission;
    return error;
  };

  const flushOutbound = () => {
    if (!channel) return;
    while (outboundQueue.length > 0) {
      const message = outboundQueue.shift();
      try { channel.postMessage(message); } catch (error) {}
    }
  };

  const sendOutbound = (message) => {
    if (!connected || !channel) { outboundQueue.push(message); return; }
    try { channel.postMessage(message); } catch (error) {}
  };

  const waitForConnection = () => {
    if (connected && channel) return Promise.resolve();
    return new Promise((resolve) => { connectWaiters.push(resolve); });
  };

  const serializeInit = (init) => {
    if (!init || typeof init !== "object") return undefined;
    let headers;
    if (init.headers) {
      try { headers = Array.from(new Headers(init.headers).entries()); } catch (error) { headers = undefined; }
    }
    return {
      method: typeof init.method === "string" ? init.method : undefined,
      body: init.body,
      headers: headers,
      query: init.query,
    };
  };

  const sendRequest = (path, init) => waitForConnection().then(() => new Promise((resolve, reject) => {
    if (typeof path !== "string") { reject(new TypeError("path must be a string")); return; }
    const signal = init && init.signal;
    if (signal && signal.aborted) { reject(abortError()); return; }
    const id = nextId++;
    let settled = false;
    const onAbort = () => {
      cleanup();
      pending.delete(id);
      try { channel.postMessage({ type: "rpc-abort", id: id }); } catch (error) {}
      if (!settled) { settled = true; reject(abortError()); }
    };
    const cleanup = () => { if (signal) signal.removeEventListener("abort", onAbort); };
    if (signal) signal.addEventListener("abort", onAbort, { once: true });
    pending.set(id, {
      kind: "request",
      resolve: (value) => {
        if (settled) return;
        settled = true;
        cleanup();
        pending.delete(id);
        resolve(value);
      },
      reject: (error) => {
        if (settled) return;
        settled = true;
        cleanup();
        pending.delete(id);
        reject(error);
      },
    });
    channel.postMessage({ type: "rpc", id: id, method: "request", path: path, init: serializeInit(init) });
  }));

  const sendStream = (path, init) => waitForConnection().then(() => new Promise((resolve, reject) => {
    if (typeof path !== "string") { reject(new TypeError("path must be a string")); return; }
    const signal = init && init.signal;
    if (signal && signal.aborted) { reject(abortError()); return; }
    const id = nextId++;
    let settled = false;
    let controller = null;
    let streamError = null;
    const cleanup = () => { if (signal) signal.removeEventListener("abort", onAbort); };
    const onAbort = () => {
      cleanup();
      pending.delete(id);
      try { channel.postMessage({ type: "rpc-abort", id: id }); } catch (error) {}
      const error = abortError();
      if (controller) { try { controller.error(error); } catch (e) {} }
      if (!settled) { settled = true; reject(error); }
    };
    if (signal) signal.addEventListener("abort", onAbort, { once: true });
    pending.set(id, {
      kind: "stream",
      onOpen: (message) => {
        if (settled) return;
        const headers = new Headers();
        const pairs = Array.isArray(message.headers) ? message.headers : [];
        for (const pair of pairs) {
          try { headers.append(String(pair[0]), String(pair[1])); } catch (error) {}
        }
        const status = typeof message.status === "number" ? message.status : 200;
        let body = null;
        if (status !== 204 && status !== 205 && status !== 304) {
          body = new ReadableStream({
            start(c) {
              controller = c;
              if (streamError) { try { c.error(streamError); } catch (error) {} }
            },
            cancel() {
              try { channel.postMessage({ type: "rpc-abort", id: id }); } catch (error) {}
              cleanup();
              pending.delete(id);
            },
          });
        }
        settled = true;
        resolve(new Response(body, {
          status: status,
          statusText: typeof message.statusText === "string" ? message.statusText : "",
          headers: headers,
        }));
      },
      onChunk: (chunk) => {
        if (!controller) return;
        try { controller.enqueue(chunk instanceof Uint8Array ? chunk : new Uint8Array(chunk)); } catch (error) {}
      },
      onEnd: () => {
        cleanup();
        pending.delete(id);
        if (controller) { try { controller.close(); } catch (error) {} }
      },
      onError: (payload) => {
        const error = toError(payload);
        streamError = error;
        if (!settled) {
          cleanup();
          pending.delete(id);
          settled = true;
          reject(error);
          return;
        }
        if (controller) { try { controller.error(error); } catch (e) {} }
        cleanup();
        pending.delete(id);
      },
    });
    channel.postMessage({ type: "rpc", id: id, method: "stream", path: path, init: serializeInit(init) });
  }));

  const receive = (message) => {
    if (!message || typeof message !== "object") return;
    if (message.type === "context") {
      context = message.context;
      if (context && typeof context === "object") {
        if (typeof context.locale === "string") document.documentElement.lang = context.locale;
        if (context.appearance === "dark" || context.appearance === "light") {
          document.documentElement.style.colorScheme = context.appearance;
        }
        if (context.tokens && typeof context.tokens === "object") {
          for (const key of Object.keys(context.tokens)) {
            const value = context.tokens[key];
            if (typeof value === "string" && key.indexOf("--") === 0) {
              document.documentElement.style.setProperty(key, value);
            }
          }
        }
      }
      for (const listener of Array.from(contextListeners)) {
        try { listener(context); } catch (error) {}
      }
      return;
    }
    const entry = pending.get(message.id);
    if (!entry) return;
    if (entry.kind === "request") {
      if (message.type === "rpc-result") entry.resolve(message.result);
      else if (message.type === "rpc-error") entry.reject(toError(message.error));
    } else {
      if (message.type === "stream-open") entry.onOpen(message);
      else if (message.type === "stream-chunk") entry.onChunk(message.chunk);
      else if (message.type === "stream-end") entry.onEnd();
      else if (message.type === "stream-error") entry.onError(message.error);
    }
  };

  const connect = (event) => {
    if (
      connected
      || event.source !== parent
      || !event.data
      || event.data.type !== "tron-page-connect"
      || event.data.instance !== instance
      || !event.ports
      || !event.ports[0]
    ) return;
    connected = true;
    channel = event.ports[0];
    channel.onmessage = (messageEvent) => receive(messageEvent.data);
    channel.start();
    flushOutbound();
    while (connectWaiters.length > 0) {
      const resolve = connectWaiters.shift();
      resolve();
    }
    try { channel.postMessage(failed ? { type: "error" } : { type: "ready", protocolVersion: 1 }); } catch (error) {}
    ready = true;
  };
  window.addEventListener("message", connect);

  window.tronPage = Object.freeze({
    protocolVersion: 1,
    get context() { return context; },
    onContext(listener) {
      if (typeof listener !== "function") return () => {};
      contextListeners.add(listener);
      if (context) { try { listener(context); } catch (error) {} }
      return () => { contextListeners.delete(listener); };
    },
    request(path, init) { return sendRequest(path, init); },
    stream(path, init) { return sendStream(path, init); },
    setPageContext(next) {
      sendOutbound({ type: "setPageContext", context: next && typeof next === "object" ? next : null });
    },
    openSession(sessionCode) {
      if (typeof sessionCode !== "string" || !sessionCode) return;
      sendOutbound({ type: "openSession", sessionCode: sessionCode });
    },
    openAssistant(options) {
      const safe = options && typeof options === "object"
        ? {
          prefill: typeof options.prefill === "string" ? options.prefill : undefined,
          autoSend: typeof options.autoSend === "boolean" ? options.autoSend : undefined,
        }
        : undefined;
      sendOutbound({ type: "openAssistant", options: safe });
    },
  });

  parent.postMessage({ type: "tron-page-ready", protocolVersion: 1, instance: instance }, "*");
})();`;

function bridgeSource(instance: string): string {
  return PAGE_BRIDGE_SOURCE.replace(
    "__CAPABILITY_PAGE_INSTANCE__",
    JSON.stringify(instance),
  );
}

/**
 * Decode CSS backslash escapes (e.g. `@\69mport`) before scanning for banned
 * constructs. Mirrors the backend `page_validation::decode_css_escapes`, so an
 * escaped `@import` / `image-set(` cannot bypass the host checks (P1-13/P2-14).
 */
function decodeCssEscapes(value: string): string {
  let result = "";
  for (let index = 0; index < value.length; index += 1) {
    const char = value[index];
    if (char !== "\\") {
      result += char;
      continue;
    }
    if (index + 1 >= value.length) {
      result += "\\";
      break;
    }
    const next = value[index + 1];
    if (next === "\n" || next === "\r" || next === "\f") {
      // Escaped newline = CSS line continuation; consume both characters.
      index += 1;
      if (next === "\r" && value[index + 1] === "\n") index += 1;
      continue;
    }
    let hex = "";
    let cursor = index + 1;
    while (cursor < value.length && hex.length < 6 && /[0-9a-fA-F]/.test(value[cursor])) {
      hex += value[cursor];
      cursor += 1;
    }
    if (hex.length > 0) {
      // One trailing whitespace after a hex escape is part of the escape.
      if (cursor < value.length && /[ \t\n\r\f]/.test(value[cursor])) cursor += 1;
      const codePoint = Number.parseInt(hex, 16);
      result += codePoint === 0 || codePoint > 0x10ffff
        ? "\uFFFD"
        : String.fromCodePoint(codePoint);
      index = cursor - 1;
      continue;
    }
    result += next;
    index += 1;
  }
  return result;
}

/**
 * Build a self-contained `srcDoc` HTML document for a `mode: "iframe"` surface
 * bundle. Mirrors the previous capability page sandbox:
 * - a single IIFE script entry is inlined, relative assets become blob URLs
 *   created inside the opaque sandbox origin;
 * - CSP is `default-src 'none'; script-src 'nonce-...'; style-src
 *   'unsafe-inline'; img-src blob:; font-src blob:; connect-src 'none';
 *   frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`;
 * - plain `<form>` elements without `action`/`method` are allowed (their
 *   submit logic runs JS and uses `window.tronPage.request`), while `action`,
 *   `method`, `formaction` attributes are still rejected.
 */
export function buildCapabilityIframeDocument(
  bundle: CapabilityIframeBundle,
  instance: string,
): CapabilityIframeDocument {
  const resources: Record<string, { type: string; data: string }> = {};

  const text = (name: string): string => {
    if (!Object.hasOwn(bundle.assets, name)) throw new Error(`Missing resource: ${name}`);
    return new TextDecoder().decode(
      Uint8Array.from(atob(bundle.assets[name] ?? ""), (char) => char.charCodeAt(0)),
    );
  };

  const resolve = (ref: string, from: string): string => {
    if (!ref || /^(?:[a-z]+:|\/\/|\/|#)/i.test(ref) || /[?#%\\]/.test(ref)) {
      throw new Error(`Unsupported resource: ${ref}`);
    }
    const path = new URL(ref, `https://pack.invalid/${from}`).pathname.slice(1);
    if (!Object.hasOwn(bundle.assets, path)) throw new Error(`Missing resource: ${path}`);
    return path;
  };

  const blobs = new Map<string, string>();
  const asset = (ref: string, from: string): string => {
    const name = resolve(ref, from);
    if (blobs.has(name)) return blobs.get(name)!;
    const type = ASSET_TYPES[name.split(".").pop() ?? ""];
    if (!type) throw new Error(`Unsupported resource type: ${name}`);
    const url = `tron-asset-${crypto.randomUUID()}`;
    resources[url] = { type, data: bundle.assets[name] };
    blobs.set(name, url);
    return url;
  };

  const css = (value: string, from: string): string => {
    const normalized = decodeCssEscapes(value);
    if (/@import|<\/style/i.test(normalized)) throw new Error("CSS imports are unsupported");
    if (/(?:-webkit-)?image-set\s*\(/i.test(normalized)) {
      throw new Error("CSS image-set() is unsupported");
    }
    return value.replace(
      /url\(\s*(['"]?)(.*?)\1\s*\)/gi,
      (_, _quote, ref: string) => {
        const trimmed = ref.trim();
        // Fragment-only references (SVG gradients/filters) stay in-document.
        if (trimmed.startsWith("#")) return `url("${trimmed}")`;
        return `url("${asset(trimmed, from)}")`;
      },
    );
  };

  const doc = new DOMParser().parseFromString(text(bundle.entry), "text/html");
  // Plain <form> is now allowed; submission still cannot escape the sandbox
  // because `form-action 'none'` and action/method/formaction remain rejected.
  if (
    doc.querySelector(
      "base, iframe, frame, object, embed, meta[http-equiv], audio, video, source",
    )
  ) {
    throw new Error("Unsupported page element");
  }

  let scripts = 0;
  for (const element of Array.from(doc.querySelectorAll("*"))) {
    for (const attr of Array.from(element.attributes)) {
      // HTML attribute names are ASCII case-insensitive; compare lowercased
      // so `ONCLICK` / `FormAction` cannot bypass the blacklist (P2-14).
      const name = attr.name.toLowerCase();
      if (
        /^on/i.test(name)
        || [
          "srcdoc",
          "srcset",
          "action",
          "formaction",
          "method",
          "ping",
          "background",
          // Form submission target/method/encoding controls (synced with the
          // backend page_validation.rs deny-list, P1-13).
          "enctype",
          "formenctype",
          "target",
          "formtarget",
          "formmethod",
          "xlink:href",
        ].includes(name)
      ) {
        throw new Error(`Unsupported attribute: ${attr.name}`);
      }
    }
    if (element.hasAttribute("style")) {
      element.setAttribute("style", css(element.getAttribute("style")!, bundle.entry));
    }
    if (element.tagName === "SCRIPT") {
      if (++scripts > 1) throw new Error("Only one script entry is supported");
      const source = element.getAttribute("src");
      if (source && !source.endsWith(".js")) throw new Error("Script entry must be JavaScript");
      const code = source ? text(resolve(source, bundle.entry)) : element.textContent ?? "";
      if (/\bimport\s*(?:\(|[{'"*])|\bexport\s|<\/script/i.test(code)) {
        throw new Error("Use a single IIFE bundle without imports");
      }
      const script = doc.createElement("script");
      script.textContent = code;
      element.replaceWith(script);
    } else if (element.tagName === "LINK") {
      if (element.getAttribute("rel") !== "stylesheet") {
        throw new Error("Only stylesheet links are supported");
      }
      const name = resolve(element.getAttribute("href") ?? "", bundle.entry);
      const style = doc.createElement("style");
      style.textContent = css(text(name), name);
      element.replaceWith(style);
    } else {
      if (element.tagName === "STYLE") {
        element.textContent = css(element.textContent ?? "", bundle.entry);
      }
      if (element.hasAttribute("src")) {
        element.setAttribute("src", asset(element.getAttribute("src")!, bundle.entry));
      }
      if (element.hasAttribute("href")) {
        const href = element.getAttribute("href")!;
        if (!href.startsWith("#")) throw new Error("Only in-page links are supported");
      }
    }
  }

  const nonce = crypto.randomUUID();
  for (const script of Array.from(doc.scripts)) script.setAttribute("nonce", nonce);

  const policy = doc.createElement("meta");
  policy.httpEquiv = "Content-Security-Policy";
  policy.content = `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src blob:; font-src blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`;
  doc.head.prepend(policy);

  const bridge = doc.createElement("script");
  bridge.setAttribute("nonce", nonce);
  bridge.textContent = bridgeSource(instance);
  policy.after(bridge);

  const html = `<!doctype html>${doc.documentElement.outerHTML}`;
  // Blob URLs belong to the opaque sandbox origin, so create them there.
  const encoded = btoa(
    Array.from(new TextEncoder().encode(html), (byte) => String.fromCharCode(byte)).join(""),
  );
  const boot = `(() => { const resources = ${JSON.stringify(resources)}; const urls = []; let html = new TextDecoder().decode(Uint8Array.from(atob(${JSON.stringify(encoded)}), c => c.charCodeAt(0))); for (const [key, asset] of Object.entries(resources)) { const url = URL.createObjectURL(new Blob([Uint8Array.from(atob(asset.data), c => c.charCodeAt(0))], {type:asset.type})); urls.push(url); html = html.split(key).join(url); } document.open(); document.write(html); document.close(); window.addEventListener('pagehide', () => urls.forEach(url => URL.revokeObjectURL(url)), {once:true}); })();`;

  return {
    html: `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="${policy.content}"><script nonce="${nonce}">${boot}</script></head><body></body></html>`,
    dispose: () => {},
  };
}

/** Backwards-friendly alias for the iframe document builder. */
export const buildIframeDocument = buildCapabilityIframeDocument;
