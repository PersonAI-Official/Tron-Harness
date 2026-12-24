import { getAuthorization } from "../api/externalAccountApi";

export const OAUTH_AUTHORIZATION_POLL_INTERVAL_MS = 1500;

export type OAuthAuthorizationWaitResult =
  | "COMPLETED"
  | "FAILED"
  | "EXPIRED"
  | "ABORTED";

export interface WaitForOAuthAuthorizationOptions {
  signal?: AbortSignal;
  /** Epoch milliseconds. A missing value falls back to a 10 minute window. */
  expiresAt?: number;
  intervalMs?: number;
}

function sleep(ms: number, signal?: AbortSignal) {
  return new Promise<void>((resolve) => {
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    function onAbort() {
      clearTimeout(timer);
      resolve();
    }
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

/**
 * Polls the shared external-account authorization session until it leaves the
 * pending state. MCP OAuth 2.1 authorization reuses the same browser callback
 * and session storage, so one helper covers both flows.
 */
export async function waitForOAuthAuthorization(
  sessionId: string,
  options: WaitForOAuthAuthorizationOptions = {}
): Promise<OAuthAuthorizationWaitResult> {
  const { signal, intervalMs = OAUTH_AUTHORIZATION_POLL_INTERVAL_MS } = options;
  // Backend timestamps are epoch milliseconds; tolerate a seconds value too.
  const rawDeadline = options.expiresAt;
  const deadline =
    rawDeadline && rawDeadline > 0
      ? rawDeadline < 1e11
        ? rawDeadline * 1000
        : rawDeadline
      : Date.now() + 10 * 60_000;

  while (true) {
    if (signal?.aborted) return "ABORTED";
    if (Date.now() > deadline) return "EXPIRED";
    let state;
    try {
      state = await getAuthorization(sessionId, signal);
    } catch (error) {
      if (signal?.aborted) return "ABORTED";
      throw error;
    }
    if (state.status === "COMPLETED") return "COMPLETED";
    if (state.status === "FAILED") return "FAILED";
    if (state.status === "EXPIRED") return "EXPIRED";
    await sleep(intervalMs, signal);
  }
}
