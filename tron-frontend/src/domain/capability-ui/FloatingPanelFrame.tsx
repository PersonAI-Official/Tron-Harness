import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";

import { cn } from "@/lib/utils";

import type { FloatingPanelFrameProps } from "./types";

const STORAGE_PREFIX = "tron.capability-ui.floating.";

interface Geometry {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface Viewport {
  width: number;
  height: number;
}

interface ResolvedOptions {
  minWidth: number;
  minHeight: number;
  maxWidth: number;
  maxHeight: number;
}

function readViewport(): Viewport {
  if (typeof window === "undefined") return { width: 1280, height: 800 };
  return {
    width: Math.max(320, window.innerWidth || 1280),
    height: Math.max(240, window.innerHeight || 800),
  };
}

function resolveOptions(options: {
  minWidth?: number;
  minHeight?: number;
  maxWidth?: number;
  maxHeight?: number;
}): ResolvedOptions {
  const minWidth = Math.max(120, options.minWidth ?? 240);
  const minHeight = Math.max(80, options.minHeight ?? 160);
  return {
    minWidth,
    minHeight,
    maxWidth: Math.max(minWidth, options.maxWidth ?? 960),
    maxHeight: Math.max(minHeight, options.maxHeight ?? 800),
  };
}

function clampGeometry(geometry: Geometry, viewport: Viewport, options: ResolvedOptions): Geometry {
  const maxWidth = Math.min(options.maxWidth, viewport.width);
  const maxHeight = Math.min(options.maxHeight, viewport.height);
  const width = Math.min(Math.max(geometry.width, options.minWidth), Math.max(options.minWidth, maxWidth));
  const height = Math.min(Math.max(geometry.height, options.minHeight), Math.max(options.minHeight, maxHeight));
  const maxX = Math.max(0, viewport.width - width);
  const maxY = Math.max(0, viewport.height - height);
  const x = Math.min(Math.max(geometry.x, 0), maxX);
  const y = Math.min(Math.max(geometry.y, 0), maxY);
  return { x, y, width, height };
}

function readStoredGeometry(storageKey: string | undefined): Geometry | null {
  if (!storageKey || typeof window === "undefined") return null;
  try {
    const raw = window.localStorage.getItem(`${STORAGE_PREFIX}${storageKey}`);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<Geometry> | null;
    if (!parsed || typeof parsed !== "object") return null;
    const { x, y, width, height } = parsed;
    if (![x, y, width, height].every((value) => typeof value === "number" && Number.isFinite(value))) {
      return null;
    }
    if ((width as number) <= 0 || (height as number) <= 0) return null;
    return { x: x as number, y: y as number, width: width as number, height: height as number };
  } catch {
    return null;
  }
}

function initialGeometry(
  props: Pick<
    FloatingPanelFrameProps,
    "storageKey" | "defaultPosition" | "defaultSize" | "minWidth" | "minHeight" | "maxWidth" | "maxHeight"
  >,
  options: ResolvedOptions,
): Geometry {
  const viewport = readViewport();
  const defaultWidth = Math.min(props.defaultSize?.width ?? 360, viewport.width - 32);
  const defaultHeight = Math.min(props.defaultSize?.height ?? 320, viewport.height - 32);
  const base: Geometry = {
    width: defaultWidth,
    height: defaultHeight,
    x: props.defaultPosition?.x ?? Math.max(16, viewport.width - defaultWidth - 24),
    y: props.defaultPosition?.y ?? Math.max(16, viewport.height - defaultHeight - 96),
  };
  return clampGeometry(readStoredGeometry(props.storageKey) ?? base, viewport, options);
}

type Interaction =
  | { kind: "drag"; pointerId: number; startX: number; startY: number; originX: number; originY: number }
  | {
    kind: "resize";
    pointerId: number;
    startX: number;
    startY: number;
    originWidth: number;
    originHeight: number;
  };

/**
 * Lightweight draggable / resizable floating window frame for `shell.overlay`
 * capability surfaces. Uses host theme CSS variables and persists its
 * geometry in localStorage when a `storageKey` is supplied.
 */
export function FloatingPanelFrame(props: FloatingPanelFrameProps) {
  const {
    title,
    icon,
    children,
    headerActions,
    storageKey,
    minWidth,
    minHeight,
    maxWidth,
    maxHeight,
    resizable = true,
    draggable = true,
    onClose,
    className,
    style,
    ariaLabel,
    zIndex = 60,
  } = props;
  const { t } = useTranslation(["capability", "common"]);

  const options = useMemo(
    () => resolveOptions({ minWidth, minHeight, maxWidth, maxHeight }),
    [minWidth, minHeight, maxWidth, maxHeight],
  );
  const optionsRef = useRef(options);
  optionsRef.current = options;

  const [geometry, setGeometry] = useState<Geometry>(() => initialGeometry(props, options));
  const [interaction, setInteraction] = useState<Interaction["kind"] | null>(null);
  const interactionRef = useRef<Interaction | null>(null);

  // Keep the frame inside the viewport when the window resizes.
  useEffect(() => {
    if (typeof window === "undefined") return;
    const onResize = () => {
      setGeometry((current) => clampGeometry(current, readViewport(), optionsRef.current));
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // Persist (debounced) whenever geometry settles.
  useEffect(() => {
    if (!storageKey || typeof window === "undefined") return;
    const timer = window.setTimeout(() => {
      try {
        window.localStorage.setItem(`${STORAGE_PREFIX}${storageKey}`, JSON.stringify(geometry));
      } catch {
        // Storage may be unavailable (quota / private mode); geometry still works in memory.
      }
    }, 120);
    return () => window.clearTimeout(timer);
  }, [geometry, storageKey]);

  const finishInteraction = useCallback((event: ReactPointerEvent<HTMLElement>) => {
    const active = interactionRef.current;
    if (!active || active.pointerId !== event.pointerId) return;
    interactionRef.current = null;
    setInteraction(null);
    try {
      event.currentTarget.releasePointerCapture(event.pointerId);
    } catch {
      // Capture may already be released.
    }
  }, []);

  const beginDrag = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    if (!draggable || event.button !== 0) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("button, a, input, textarea, select, [data-no-drag]")) return;
    event.preventDefault();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Older browsers may not support capture; pointer events still bubble.
    }
    interactionRef.current = {
      kind: "drag",
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      originX: geometry.x,
      originY: geometry.y,
    };
    setInteraction("drag");
  }, [draggable, geometry.x, geometry.y]);

  const moveDrag = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    const active = interactionRef.current;
    if (!active || active.kind !== "drag" || active.pointerId !== event.pointerId) return;
    const viewport = readViewport();
    const nextX = active.originX + (event.clientX - active.startX);
    const nextY = active.originY + (event.clientY - active.startY);
    setGeometry((current) => clampGeometry(
      { ...current, x: nextX, y: nextY },
      viewport,
      optionsRef.current,
    ));
  }, []);

  const beginResize = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    if (!resizable || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Ignore capture failure.
    }
    interactionRef.current = {
      kind: "resize",
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      originWidth: geometry.width,
      originHeight: geometry.height,
    };
    setInteraction("resize");
  }, [geometry.height, geometry.width, resizable]);

  const moveResize = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    const active = interactionRef.current;
    if (!active || active.kind !== "resize" || active.pointerId !== event.pointerId) return;
    const viewport = readViewport();
    const nextWidth = active.originWidth + (event.clientX - active.startX);
    const nextHeight = active.originHeight + (event.clientY - active.startY);
    setGeometry((current) => clampGeometry(
      { ...current, width: nextWidth, height: nextHeight },
      viewport,
      optionsRef.current,
    ));
  }, []);

  const endInteraction = useCallback((event: ReactPointerEvent<HTMLDivElement | HTMLDivElement>) => {
    finishInteraction(event as ReactPointerEvent<HTMLElement>);
  }, [finishInteraction]);

  const panelLabel = ariaLabel
    ?? (typeof title === "string" && title.trim() ? title : undefined)
    ?? t("floating.dragHint");

  return (
    <section
      data-capability-floating-panel=""
      data-capability-floating-dragging={interaction === "drag" ? "" : undefined}
      data-capability-floating-resizing={interaction === "resize" ? "" : undefined}
      aria-label={panelLabel}
      className={cn(
        "fixed flex flex-col overflow-hidden rounded-[var(--tron-dialog-radius,0.75rem)] border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] text-[var(--color-on-surface)] shadow-[0_18px_50px_rgba(0,0,0,0.24)]",
        interaction && "select-none",
        className,
      )}
      style={{
        left: geometry.x,
        top: geometry.y,
        width: geometry.width,
        height: geometry.height,
        zIndex,
        ...style,
      }}
    >
      <div
        data-capability-floating-titlebar=""
        className={cn(
          "flex h-9 shrink-0 items-center gap-2 border-b border-[var(--color-outline-variant)] bg-[var(--color-surface-container,var(--color-elevated-surface))] px-3",
          draggable ? "cursor-grab touch-none active:cursor-grabbing" : undefined,
        )}
        onPointerDown={beginDrag}
        onPointerMove={moveDrag}
        onPointerUp={endInteraction}
        onPointerCancel={endInteraction}
      >
        {icon ? <span className="flex size-4 shrink-0 items-center justify-center" aria-hidden="true">{icon}</span> : null}
        <span className="min-w-0 flex-1 truncate text-xs font-medium">{title}</span>
        {headerActions ? <div className="flex shrink-0 items-center gap-1" data-no-drag>{headerActions}</div> : null}
        {onClose ? (
          <button
            type="button"
            data-no-drag
            aria-label={t("common:actions.close")}
            title={t("common:actions.close")}
            className="flex size-6 shrink-0 items-center justify-center rounded-md text-[var(--color-on-surface-variant,var(--color-on-surface))] opacity-70 transition-opacity hover:bg-[color-mix(in_srgb,var(--color-on-surface)_10%,transparent)] hover:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            onClick={onClose}
          >
            <X size={14} aria-hidden="true" />
          </button>
        ) : null}
      </div>
      <div className="min-h-0 flex-1 overflow-auto">{children}</div>
      {resizable ? (
        <div
          role="separator"
          aria-orientation="horizontal"
          aria-label={t("floating.resizeHint")}
          title={t("floating.resizeHint")}
          data-capability-floating-resize=""
          className="absolute right-0 bottom-0 size-4 cursor-nwse-resize touch-none bg-[linear-gradient(135deg,transparent_0,transparent_55%,var(--color-outline-variant)_55%,var(--color-outline-variant)_70%,transparent_70%,transparent_80%,var(--color-outline-variant)_80%,var(--color-outline-variant)_90%,transparent_90%)] opacity-70"
          onPointerDown={beginResize}
          onPointerMove={moveResize}
          onPointerUp={endInteraction}
          onPointerCancel={endInteraction}
        />
      ) : null}
    </section>
  );
}

export default FloatingPanelFrame;
