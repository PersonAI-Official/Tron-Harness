import { useEffect, type RefObject } from "react";

export interface OccluderRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  radius: number;
}

type OccluderListener = (rect: OccluderRect | null) => void;

const registeredElements = new Set<HTMLElement>();
const listeners = new Set<OccluderListener>();

let resizeObserver: ResizeObserver | null = null;
let attrObserver: MutationObserver | null = null;
let windowListening = false;
let currentRect: OccluderRect | null = null;
let scheduledFrame = 0;

/**
 * Parse CSS color string to check if alpha is effectively opaque (>= 0.999).
 * Handles rgb/rgba, color(... / alpha), oklch(... / alpha), hex, etc.
 * Computed backgroundColor is almost always rgb(...) or rgba(..., a) or color(... / a).
 */
export function isOpaqueBackground(style: CSSStyleDeclaration): boolean {
  if (style.display === "none" || style.visibility !== "visible") return false;
  const opacity = Number.parseFloat(style.opacity);
  if (Number.isFinite(opacity) && opacity < 0.999) return false;

  const bg = style.backgroundColor.trim().toLowerCase();
  if (!bg || bg === "transparent") return false;

  // rgba(r, g, b, a) or hsla(h, s, l, a)
  const commaAlpha = /^(?:rgba|hsla)\([^)]*,\s*([0-9.]+%?)\s*\)$/.exec(bg);
  if (commaAlpha) {
    const raw = commaAlpha[1];
    const alpha = raw.endsWith("%") ? Number.parseFloat(raw) / 100 : Number.parseFloat(raw);
    return Number.isFinite(alpha) && alpha >= 0.999;
  }

  // Modern CSS Color 4 syntax: rgb(r g b / a), oklch(l c h / a), color(srgb r g b / a)
  const slashAlpha = /\/\s*([0-9.]+%?)\s*\)$/.exec(bg);
  if (slashAlpha) {
    const raw = slashAlpha[1];
    const alpha = raw.endsWith("%") ? Number.parseFloat(raw) / 100 : Number.parseFloat(raw);
    return Number.isFinite(alpha) && alpha >= 0.999;
  }

  // rgb(r, g, b) / hsl(h, s, l) without alpha or #rrggbb
  return true;
}

function measureActiveOccluder(): OccluderRect | null {
  let best: OccluderRect | null = null;
  let bestArea = 0;

  for (const el of registeredElements) {
    if (!el.isConnected) continue;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) continue;

    const style = getComputedStyle(el);
    if (!isOpaqueBackground(style)) continue;

    const area = rect.width * rect.height;
    if (area <= bestArea) continue;

    const radii = [
      Number.parseFloat(style.borderTopLeftRadius) || 0,
      Number.parseFloat(style.borderTopRightRadius) || 0,
      Number.parseFloat(style.borderBottomLeftRadius) || 0,
      Number.parseFloat(style.borderBottomRightRadius) || 0,
    ];
    const maxRadius = Math.max(...radii);

    bestArea = area;
    best = {
      left: rect.left,
      top: rect.top,
      right: rect.right,
      bottom: rect.bottom,
      radius: Math.ceil(maxRadius) + 2,
    };
  }

  return best;
}

function rectsEqual(a: OccluderRect | null, b: OccluderRect | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    Math.abs(a.left - b.left) < 0.5 &&
    Math.abs(a.top - b.top) < 0.5 &&
    Math.abs(a.right - b.right) < 0.5 &&
    Math.abs(a.bottom - b.bottom) < 0.5 &&
    a.radius === b.radius
  );
}

function notifyNow() {
  scheduledFrame = 0;
  const next = measureActiveOccluder();
  if (rectsEqual(currentRect, next)) return;
  currentRect = next;
  for (const listener of listeners) {
    listener(currentRect);
  }
}

function scheduleNotify() {
  if (listeners.size === 0) return;
  if (scheduledFrame) return;
  scheduledFrame = requestAnimationFrame(notifyNow);
}

function ensureObservers() {
  if (listeners.size === 0) return;
  if (!resizeObserver) {
    resizeObserver = new ResizeObserver(() => {
      // Measure synchronously on resize so CodeRain can repaint before browser paint.
      if (scheduledFrame) {
        cancelAnimationFrame(scheduledFrame);
        scheduledFrame = 0;
      }
      notifyNow();
    });
    for (const el of registeredElements) {
      resizeObserver.observe(el);
    }
  }
  if (!attrObserver) {
    attrObserver = new MutationObserver(() => {
      scheduleNotify();
    });
    attrObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme", "data-skin", "style"],
    });
  }
  if (!windowListening) {
    windowListening = true;
    window.addEventListener("resize", scheduleNotify);
  }
}

function teardownObserversIfIdle() {
  if (listeners.size > 0) return;
  if (scheduledFrame) {
    cancelAnimationFrame(scheduledFrame);
    scheduledFrame = 0;
  }
  resizeObserver?.disconnect();
  resizeObserver = null;
  attrObserver?.disconnect();
  attrObserver = null;
  if (windowListening) {
    windowListening = false;
    window.removeEventListener("resize", scheduleNotify);
  }
  currentRect = null;
}

export function subscribeBackgroundOccluder(listener: OccluderListener): () => void {
  listeners.add(listener);
  ensureObservers();
  currentRect = measureActiveOccluder();
  listener(currentRect);

  return () => {
    listeners.delete(listener);
    teardownObserversIfIdle();
  };
}

/**
 * Register an opaque surface element (e.g. .tron-workspace-surface) so
 * background effects like CodeRain can cull occluded areas without altering layout.
 */
export function useBackgroundOccluder(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    registeredElements.add(el);
    resizeObserver?.observe(el);
    if (listeners.size > 0) {
      notifyNow();
    }

    return () => {
      registeredElements.delete(el);
      resizeObserver?.unobserve(el);
      if (listeners.size > 0) {
        scheduleNotify();
      }
    };
  }, [ref]);
}
