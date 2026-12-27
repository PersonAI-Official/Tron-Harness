import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { getCurrentLocale, i18n } from "@/i18n";
import { requestApi } from "@/shared/api/httpClient";
import { cn } from "@/lib/utils";

import { createCapabilityBridge, serializeCapabilityError } from "./bridgeProxy";
import { readCapabilityAppearance } from "./capabilityEnvironment";
import {
  getCapabilityPageContextForPack,
  setCapabilityPageContext,
} from "./capabilityPageContext";
import { getCapabilitySurfacePack, useCapabilityPackSurfaces } from "./capabilityUiStore";
import { buildCapabilityIframeDocument } from "./iframeDocument";
import type {
  CapabilityApiInit,
  CapabilityIframeBundle,
  CapabilityIframeContext,
  CapabilityPageContext,
  CapabilitySurfaceCatalog,
} from "./types";

export interface CapabilityIframePageProps {
  packId: string;
  surfaceId: string;
  /** Optional title override; otherwise the bundle / catalogue title is used. */
  title?: Record<string, string>;
  className?: string;
}

type IframeErrorKey = "load" | "protocol" | "changed";

interface IframeRpcInit {
  method?: string;
  body?: unknown;
  headers?: Array<[string, string]>;
  query?: Record<string, string | number | boolean | null | undefined>;
}

interface IframeRpcMessage {
  type: "rpc";
  id: number;
  method: "request" | "stream";
  path: string;
  init?: IframeRpcInit;
}

function toCapabilityApiInit(raw: IframeRpcInit | undefined, signal: AbortSignal): CapabilityApiInit {
  const init: CapabilityApiInit = { signal };
  if (!raw || typeof raw !== "object") return init;
  if (typeof raw.method === "string") init.method = raw.method;
  if (raw.body !== undefined) init.body = raw.body;
  if (Array.isArray(raw.headers)) {
    const headers = new Headers();
    for (const pair of raw.headers) {
      if (!Array.isArray(pair) || pair.length < 2) continue;
      try {
        headers.append(String(pair[0]), String(pair[1]));
      } catch {
        // Ignore invalid header names/values supplied by the page.
      }
    }
    init.headers = headers;
  }
  if (raw.query && typeof raw.query === "object") {
    init.query = raw.query;
  }
  return init;
}

/**
 * Full-page sandbox for a `mode: "iframe"` capability surface. Fetches the
 * pack-relative `CapabilityIframeBundle`, builds a self-contained `srcDoc`
 * (CSP + inlined IIFE + blob assets), and proxies `window.tronPage` RPCs
 * (`request` / `stream` / page context / chat openers) through the same
 * permission-aware bridge used by native slot plugins.
 */
export function CapabilityIframePage({
  packId,
  surfaceId,
  title,
  className,
}: CapabilityIframePageProps) {
  const { t } = useTranslation("capability");
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [revision, setRevision] = useState(0);
  const [loaded, setLoaded] = useState<{ html: string; title: Record<string, string> }>();
  const [error, setError] = useState<IframeErrorKey | "">("");
  const [ready, setReady] = useState(false);

  const pack = useCapabilityPackSurfaces(packId);
  const descriptor = pack?.surfaces.find((surface) => surface.id === surfaceId);

  useEffect(() => {
    if (typeof window === "undefined" || !packId || !surfaceId) return;
    const controller = new AbortController();
    let alive = true;
    let dispose: (() => void) | undefined;
    let port: MessagePort | undefined;
    let identity: string | undefined;
    let checking = false;
    let handshakeCompleted = false;
    let timeout: ReturnType<typeof setTimeout> | undefined;
    const rpcControllers = new Map<number, AbortController>();
    const bridge = createCapabilityBridge(packId, () => getCapabilitySurfacePack(packId));
    const instance = crypto.randomUUID();
    const endpoint = "GET /api/v1/capabilities/packs/{id}/surfaces/{surface}";
    const options = {
      pathParams: { id: packId, surface: surfaceId },
      signal: controller.signal,
    };

    setLoaded(undefined);
    setError("");
    setReady(false);

    const post = (payload: unknown): void => {
      try {
        port?.postMessage(payload);
      } catch (postError) {
        console.warn("[capability-ui] failed to post iframe RPC response", postError);
      }
    };

    const stop = (message: IframeErrorKey): void => {
      if (!alive) return;
      setLoaded(undefined);
      setError(message);
      setReady(false);
      for (const pendingController of rpcControllers.values()) pendingController.abort();
      rpcControllers.clear();
      port?.close();
      port = undefined;
      dispose?.();
      dispose = undefined;
    };

    const readContext = (): CapabilityIframeContext => {
      const style = getComputedStyle(document.body);
      const tokens: Record<string, string> = {};
      for (let index = 0; index < style.length; index += 1) {
        const name = style.item(index);
        if (name.startsWith("--color-")) tokens[name] = style.getPropertyValue(name);
      }
      return {
        packId,
        surfaceId,
        pageId: surfaceId,
        locale: getCurrentLocale(),
        appearance: readCapabilityAppearance(),
        tokens,
      };
    };

    const sendContext = (): void => {
      post({ type: "context", context: readContext() });
    };

    const handlePageContext = (next: unknown): void => {
      if (next === null || next === undefined) {
        // Use the exact per-pack context: the merged snapshot is route-scoped
        // and no longer carries canonical ids when the route has changed.
        const current = getCapabilityPageContextForPack(packId);
        if (current && (current.surfaceId === undefined || current.surfaceId === surfaceId)) {
          setCapabilityPageContext(packId, null);
        }
        return;
      }
      if (typeof next !== "object") return;
      const record = next as Record<string, unknown>;
      setCapabilityPageContext(packId, {
        ...(record as CapabilityPageContext),
        // The page can only contribute a context for the surface it belongs to.
        surfaceId,
      });
    };

    const handleRpc = (message: IframeRpcMessage): void => {
      const { id, path } = message;
      if (typeof id !== "number" || typeof path !== "string") return;
      const rpcController = new AbortController();
      rpcControllers.set(id, rpcController);
      const init = toCapabilityApiInit(message.init, rpcController.signal);

      if (message.method === "stream") {
        void (async () => {
          try {
            const response = await bridge.api.stream(path, init);
            post({
              type: "stream-open",
              id,
              status: response.status,
              statusText: response.statusText,
              headers: Array.from(response.headers.entries()),
            });
            const body = response.body;
            if (body) {
              const reader = body.getReader();
              try {
                for (;;) {
                  const { value, done } = await reader.read();
                  if (done) break;
                  if (value) post({ type: "stream-chunk", id, chunk: value });
                }
              } finally {
                reader.releaseLock();
              }
            }
            post({ type: "stream-end", id });
          } catch (rpcError) {
            post({ type: "stream-error", id, error: serializeCapabilityError(rpcError) });
          } finally {
            rpcControllers.delete(id);
          }
        })();
        return;
      }

      void bridge.api.request<unknown>(path, init).then(
        (result) => {
          post({ type: "rpc-result", id, result });
        },
        (rpcError: unknown) => {
          post({ type: "rpc-error", id, error: serializeCapabilityError(rpcError) });
        },
      ).finally(() => {
        rpcControllers.delete(id);
      });
    };

    const handlePortMessage = (messageEvent: MessageEvent): void => {
      if (!alive) return;
      const message = messageEvent.data as
        | IframeRpcMessage
        | { type: string; [key: string]: unknown }
        | null;
      if (!message || typeof message !== "object") return;
      switch (message.type) {
        case "error":
          if (timeout) clearTimeout(timeout);
          // P1-22: only startup failures (before `ready`) may destroy the
          // page. After the handshake a page-reported error is logged and the
          // iframe stays mounted.
          if (!handshakeCompleted) {
            stop("load");
          } else {
            console.warn("[capability-ui] iframe page reported an error after ready; keeping it mounted");
          }
          break;
        case "ready":
          if (message.protocolVersion === 1) {
            if (timeout) clearTimeout(timeout);
            handshakeCompleted = true;
            setReady(true);
            sendContext();
          }
          break;
        case "rpc":
          handleRpc(message as IframeRpcMessage);
          break;
        case "rpc-abort": {
          const id = (message as { id?: unknown }).id;
          if (typeof id === "number") rpcControllers.get(id)?.abort();
          break;
        }
        case "setPageContext":
          handlePageContext((message as { context?: unknown }).context);
          break;
        case "openSession": {
          const sessionCode = (message as { sessionCode?: unknown }).sessionCode;
          if (typeof sessionCode === "string" && sessionCode) bridge.chat.openSession(sessionCode);
          break;
        }
        case "openAssistant": {
          const rawOptions = (message as { options?: unknown }).options;
          const options = rawOptions && typeof rawOptions === "object"
            ? rawOptions as { prefill?: unknown; autoSend?: unknown }
            : undefined;
          bridge.chat.openAssistant(options
            ? {
              ...(typeof options.prefill === "string" ? { prefill: options.prefill } : {}),
              ...(typeof options.autoSend === "boolean" ? { autoSend: options.autoSend } : {}),
            }
            : undefined);
          break;
        }
        default:
          break;
      }
    };

    const connect = (event: MessageEvent): void => {
      if (
        !alive
        || port
        || event.source !== frameRef.current?.contentWindow
        || event.data?.type !== "tron-page-ready"
        || event.data?.instance !== instance
      ) {
        return;
      }
      if (event.data.protocolVersion !== 1) {
        stop("protocol");
        return;
      }
      const channel = new MessageChannel();
      port = channel.port1;
      port.onmessage = handlePortMessage;
      port.start();
      frameRef.current?.contentWindow?.postMessage(
        { type: "tron-page-connect", instance },
        "*",
        [channel.port2],
      );
    };
    window.addEventListener("message", connect);

    requestApi<CapabilityIframeBundle>(endpoint, options).then((bundle) => {
      if (!alive) return;
      try {
        const document = buildCapabilityIframeDocument(bundle, instance);
        dispose = document.dispose;
        identity = `${bundle.version}:${bundle.digest}`;
        setLoaded({ html: document.html, title: bundle.title ?? {} });
        timeout = setTimeout(() => stop("load"), 15000);
      } catch (buildError) {
        console.warn("[capability-ui] failed to build iframe page document", buildError);
        stop("load");
      }
    }).catch(() => {
      if (alive && !controller.signal.aborted) stop("load");
    });

    const fetchBundleAndCompare = async (): Promise<void> => {
      try {
        const bundle = await requestApi<CapabilityIframeBundle>(endpoint, options);
        if (alive && `${bundle.version}:${bundle.digest}` !== identity) stop("changed");
      } catch {
        if (alive && !controller.signal.aborted) stop("changed");
      }
    };

    const verify = async (): Promise<void> => {
      if (!alive || !identity || checking) return;
      checking = true;
      try {
        await fetchBundleAndCompare();
      } finally {
        checking = false;
      }
    };

    // P2-13: window focus fires often. Probe the lightweight `/surfaces`
    // catalogue and compare its version/digest with the loaded bundle first;
    // only a changed catalogue triggers the (up to 16 MiB) bundle refetch.
    const verifyOnFocus = async (): Promise<void> => {
      if (!alive || !identity || checking) return;
      checking = true;
      try {
        const catalog = await requestApi<CapabilitySurfaceCatalog>(
          "GET /api/v1/capabilities/surfaces",
          { signal: controller.signal },
        );
        if (!alive || controller.signal.aborted) return;
        const packs = Array.isArray(catalog?.packs) ? catalog.packs : [];
        const catalogPack = packs.find((item) => item.packId === packId);
        const catalogIdentity = catalogPack ? `${catalogPack.version}:${catalogPack.digest}` : null;
        if (catalogIdentity === identity) return;
        await fetchBundleAndCompare();
      } catch {
        // A focus-triggered catalogue probe is best-effort: transient network
        // failures must not tear down an already healthy page.
      } finally {
        checking = false;
      }
    };

    const observer = new MutationObserver(sendContext);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "style", "data-theme", "data-skin", "lang"],
    });
    observer.observe(document.body, {
      attributes: true,
      attributeFilter: ["class", "style", "data-skin"],
    });
    i18n.on("languageChanged", sendContext);
    window.addEventListener("tron:navigation-updated", verify);
    window.addEventListener("tron:capability-resources-changed", verify);
    window.addEventListener("focus", verifyOnFocus);

    return () => {
      alive = false;
      controller.abort();
      if (timeout) clearTimeout(timeout);
      for (const pendingController of rpcControllers.values()) pendingController.abort();
      rpcControllers.clear();
      port?.close();
      dispose?.();
      observer.disconnect();
      i18n.off("languageChanged", sendContext);
      window.removeEventListener("message", connect);
      window.removeEventListener("tron:navigation-updated", verify);
      window.removeEventListener("tron:capability-resources-changed", verify);
      window.removeEventListener("focus", verifyOnFocus);
      const current = getCapabilityPageContextForPack(packId);
      if (current && (current.surfaceId === undefined || current.surfaceId === surfaceId)) {
        setCapabilityPageContext(packId, null);
      }
    };
  }, [packId, surfaceId, revision]);

  const locale = getCurrentLocale();
  const effectiveTitle = loaded?.title ?? descriptor?.title ?? title ?? {};
  const label = effectiveTitle[locale]
    ?? effectiveTitle[locale.startsWith("zh") ? "zh-CN" : "en-US"]
    ?? surfaceId;

  return (
    <div
      data-capability-iframe-page=""
      data-capability-pack-id={packId}
      data-capability-surface-id={surfaceId}
      className={cn("flex h-full min-h-80 flex-col gap-3", className)}
    >
      {error ? (
        <div role="alert" className="p-6">
          <p>{t(`iframe.${error}`)}</p>
          <Button className="mt-3" onClick={() => setRevision((value) => value + 1)}>
            {t("retry")}
          </Button>
        </div>
      ) : (
        <>
          {!ready && <p role="status">{t("iframe.loading")}</p>}
          {loaded && (
            <iframe
              key="capability-frame"
              ref={frameRef}
              title={label}
              // allow-forms lets a plain <form> submit event fire (so JS can
              // preventDefault + call tronPage); CSP `form-action 'none'` still
              // blocks any real navigation from the form.
              sandbox="allow-scripts allow-forms"
              referrerPolicy="no-referrer"
              srcDoc={loaded.html}
              className="min-h-80 w-full flex-1 border-0"
            />
          )}
        </>
      )}
    </div>
  );
}

export default CapabilityIframePage;
