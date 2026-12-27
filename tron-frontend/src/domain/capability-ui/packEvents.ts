import { getCurrentLocale } from "@/i18n";

import type { CapabilityPackEvent } from "./types";

const INITIAL_RETRY_DELAY = 1000;
const MAX_RETRY_DELAY = 30000;

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve();
      return;
    }
    const onAbort = () => {
      window.clearTimeout(timer);
      resolve();
    };
    const timer = window.setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal.addEventListener("abort", onAbort, { once: true });
  });
}

interface SseFrame {
  event: string;
  data: string;
}

function parseSseBlock(block: string): SseFrame | null {
  let event = "message";
  const dataLines: string[] = [];
  for (const line of block.split(/\r?\n/)) {
    if (!line || line.startsWith(":")) continue;
    const colon = line.indexOf(":");
    const field = colon >= 0 ? line.slice(0, colon) : line;
    let value = colon >= 0 ? line.slice(colon + 1) : "";
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "event") event = value;
    else if (field === "data") dataLines.push(value);
  }
  if (dataLines.length === 0) return null;
  return { event, data: dataLines.join("\n") };
}

interface ReadStreamCallbacks {
  onReady: () => void;
  onEvent: (event: CapabilityPackEvent) => void;
  /** The server dropped events for this subscriber; the stream is still alive. */
  onResync: (skipped: number) => void;
}

async function readCapabilityEventStream(
  body: ReadableStream<Uint8Array>,
  callbacks: ReadStreamCallbacks,
  signal: AbortSignal,
): Promise<void> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  try {
    for (;;) {
      if (signal.aborted) return;
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, "\n");
      for (;;) {
        const separator = buffer.indexOf("\n\n");
        if (separator < 0) break;
        const block = buffer.slice(0, separator);
        buffer = buffer.slice(separator + 2);
        const frame = parseSseBlock(block);
        if (!frame) continue;
        if (frame.event === "ready") {
          callbacks.onReady();
          continue;
        }
        // P1-12: a slow subscriber missed events. The backend sends
        // `event: resync` with `{packId, skipped}` instead of silently dropping
        // them; surface it as a `pack.invalidated` event so the loader refreshes
        // the catalogue and plugin listeners resynchronize their state.
        if (frame.event === "resync") {
          let skipped = 0;
          try {
            const payload: unknown = JSON.parse(frame.data);
            if (
              payload !== null
              && typeof payload === "object"
              && typeof (payload as { skipped?: unknown }).skipped === "number"
            ) {
              skipped = (payload as { skipped: number }).skipped;
            }
          } catch {
            // Malformed resync payload: still resynchronize with skipped = 0.
          }
          try {
            callbacks.onResync(skipped);
          } catch (error) {
            console.warn("[capability-ui] pack resync listener failed", error);
          }
          continue;
        }
        if (frame.event !== "pack-event") continue;
        let payload: unknown;
        try {
          payload = JSON.parse(frame.data);
        } catch {
          continue;
        }
        if (!payload || typeof payload !== "object") continue;
        const event = payload as CapabilityPackEvent;
        if (typeof event.topic !== "string") continue;
        try {
          callbacks.onEvent(event);
        } catch (error) {
          console.warn("[capability-ui] pack event listener failed", error);
        }
      }
    }
  } finally {
    reader.releaseLock();
  }
}

/**
 * Maintain one cookie-authenticated SSE connection for a pack (fetch stream
 * reader; EventSource cannot send `Accept-Language` nor survive a reconnect
 * policy we control). Reconnects with exponential backoff until `signal`
 * aborts or the pack is gone (`HTTP 404`, e.g. after uninstall / disable —
 * the event hub removed its channel, so retrying would spin forever).
 * `ready` frames reset the backoff.
 */
export function startCapabilityPackEventStream(
  packId: string,
  onEvent: (event: CapabilityPackEvent) => void,
  signal: AbortSignal,
): void {
  if (typeof window === "undefined" || signal.aborted) return;
  let attempt = 0;

  const run = async (): Promise<void> => {
    while (!signal.aborted) {
      try {
        const response = await fetch(
          `/api/v1/capabilities/packs/${encodeURIComponent(packId)}/events`,
          {
            method: "GET",
            credentials: "include",
            cache: "no-store",
            headers: {
              Accept: "text/event-stream",
              "Accept-Language": getCurrentLocale(),
            },
            signal,
          },
        );
        // The pack is not installed/enabled anymore (uninstall removes the
        // event hub channel and the route then answers 404). Stop the reconnect
        // loop: a later install re-mounts the loader, which opens a new stream.
        if (response.status === 404) {
          if (signal.aborted) return;
          // Ask the loader to reconcile its catalogue once so a pack removed
          // out-of-band is unmounted instead of keeping a dead stream.
          try {
            onEvent({
              packId,
              topic: "pack.invalidated",
              timestamp: new Date().toISOString(),
              data: { resync: true, skipped: 0, unavailable: true },
            });
          } catch (error) {
            console.warn(`[capability-ui] pack unavailable handler failed for ${packId}`, error);
          }
          return;
        }
        if (!response.ok || !response.body) {
          throw new Error(`SSE request failed with ${response.status}`);
        }
        await readCapabilityEventStream(
          response.body,
          {
            onReady: () => {
              attempt = 0;
            },
            onEvent,
            onResync: (skipped) => {
              if (signal.aborted) return;
              // Same handling as `topic === "pack.invalidated"`: the loader
              // schedules a catalogue refresh and plugin listeners are told to
              // resynchronize (`data.resync` marks the synthetic event).
              onEvent({
                packId,
                topic: "pack.invalidated",
                timestamp: new Date().toISOString(),
                data: { resync: true, skipped },
              });
            },
          },
          signal,
        );
      } catch (error) {
        if (signal.aborted) return;
        console.warn(`[capability-ui] pack event stream disconnected for ${packId}`, error);
      }
      if (signal.aborted) return;
      const delay = Math.min(MAX_RETRY_DELAY, INITIAL_RETRY_DELAY * 2 ** Math.min(attempt, 5));
      attempt += 1;
      await sleep(delay, signal);
    }
  };

  void run();
}
