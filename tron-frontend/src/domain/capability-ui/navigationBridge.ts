type CapabilityNavigator = (to: string) => void;

let activeNavigator: CapabilityNavigator | null = null;

/**
 * Register the host router's navigate function so `ctx.ui.navigate`,
 * `ctx.chat.openSession` and the iframe bridge use React Router instead of a
 * history fallback. Call once from a component rendered under the router:
 * `useEffect(() => registerCapabilityNavigator((to) => navigate(to)), [navigate])`.
 */
export function registerCapabilityNavigator(navigate: CapabilityNavigator): () => void {
  activeNavigator = navigate;
  return () => {
    if (activeNavigator === navigate) activeNavigator = null;
  };
}

function isSafeAppPath(to: string): boolean {
  return typeof to === "string"
    && to.startsWith("/")
    && !to.startsWith("//")
    && !to.includes("\\")
    && !/[\u0000-\u001f\u007f]/.test(to);
}

/**
 * Navigate within the Tron application. Only same-origin absolute paths are
 * accepted; plugins cannot navigate to external origins.
 */
export function navigateCapability(to: string): void {
  if (!isSafeAppPath(to)) {
    console.warn(`[capability-ui] refused to navigate to unsupported path: ${String(to)}`);
    return;
  }
  if (activeNavigator) {
    activeNavigator(to);
    return;
  }
  if (typeof window === "undefined") return;
  try {
    window.history.pushState({}, "", to);
    window.dispatchEvent(new PopStateEvent("popstate"));
  } catch {
    window.location.assign(to);
  }
}
