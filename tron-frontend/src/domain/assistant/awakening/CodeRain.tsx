import { useEffect, useRef } from "react";
import { subscribeBackgroundOccluder, type OccluderRect } from "@/shared/theme/backgroundOccluder";

interface CodeRainRegion {
  x: number;
  y: number;
  w: number;
  h: number;
}

function computeVisibleRegions(
  w: number,
  h: number,
  ratio: number,
  occluder: OccluderRect | null,
): CodeRainRegion[] {
  if (!occluder || w <= 0 || h <= 0 || ratio <= 0) {
    return w > 0 && h > 0 ? [{ x: 0, y: 0, w, h }] : [];
  }

  // Align the vertical split line to physical pixel boundaries so columns never blur or seam.
  const leftW = Math.min(w, Math.round(Math.max(0, occluder.left + occluder.radius) * ratio) / ratio);
  const topH = Math.min(h, Math.round(Math.max(0, occluder.top + occluder.radius) * ratio) / ratio);
  const culledW = Math.max(0, w - leftW);
  const culledH = Math.max(0, h - topH);

  // Fall back to a single full-viewport canvas when the occluded hole is too small to matter.
  if (culledW <= 64 || culledH <= 64 || (culledW * culledH) / (w * h) < 0.25) {
    return [{ x: 0, y: 0, w, h }];
  }

  const regions: CodeRainRegion[] = [];
  if (leftW > 0) {
    regions.push({ x: 0, y: 0, w: leftW, h });
  }
  if (culledW > 0 && topH > 0) {
    regions.push({ x: leftW, y: 0, w: culledW, h: topH });
  }
  return regions.length > 0 ? regions : [{ x: 0, y: 0, w, h }];
}

export function CodeRain({
  active = true,
  departing = false,
  cullOccluded = false,
}: {
  active?: boolean;
  departing?: boolean;
  cullOccluded?: boolean;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvas0Ref = useRef<HTMLCanvasElement>(null);
  const canvas1Ref = useRef<HTMLCanvasElement>(null);
  const departure = useRef<number | null>(null);

  useEffect(() => {
    departure.current = departing ? performance.now() : null;
  }, [departing]);

  useEffect(() => {
    if (!active) return;
    const container = containerRef.current;
    const c0 = canvas0Ref.current;
    const c1 = canvas1Ref.current;
    if (!container || !c0 || !c1) return;

    const ctx0 = c0.getContext("2d");
    const ctx1 = c1.getContext("2d");
    if (!ctx0 || !ctx1) return;

    const slots = [
      { canvas: c0, ctx: ctx0 },
      { canvas: c1, ctx: ctx1 },
    ];

    type Strip = {
      canvas: HTMLCanvasElement;
      context: CanvasRenderingContext2D;
      size: number;
      length: number;
      seed: number;
      brightness: number;
      nextMutation: number;
      lastUsedFrame: number;
      width: number;
      height: number;
      alpha: number[];
    };
    type Drop = { x: number; y: number; speed: number; alpha: number; strip: Strip };

    let frame = 0;
    let last = 0;
    let w = 0;
    let h = 0;
    let ratio = 0;
    let frameTick = 0;
    let strips: Strip[] = [];
    let drops: Drop[] = [];
    let occluder: OccluderRect | null = null;
    let regions: CodeRainRegion[] = [];
    let windowFocused = typeof document.hasFocus === "function" ? document.hasFocus() : true;
    let light = document.documentElement.dataset.theme === "light";

    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const reduced = () => {
      const policy = document.documentElement.dataset.tronMotionPolicy;
      return policy === "off" || policy === "reduced" || (policy !== "full" && media.matches);
    };

    // Keep script families equally represented rather than letting the longest
    // alphabet dominate. Latin includes extended letters and Roman numerals.
    const glyphFamilies = [
      "天地玄黄宇宙洪荒光影星河万物心知觉醒未来山川风雨日月",
      "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
      "0123456789",
      "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞßæœøåⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩ",
      "アイウエオカキクケコサシスセソタチツテトナニヌネノ",
      "<>:{}[]/+=∑∂∞λΩ",
    ];

    const paintCell = (strip: Strip, j: number, tick: number) => {
      const c = strip.context;
      const y = 8 + (strip.length - 1 - j) * strip.size;
      c.clearRect(0, y, strip.width, strip.size);
      c.globalAlpha = strip.alpha[j];
      c.fillStyle = light ? (j === 0 ? "#111" : j < 4 ? "#444" : "#777") : (j === 0 ? "#d2ffe1" : j < 4 ? "#68ff99" : "#14e157");
      const n = strip.seed + j * 17 + tick;
      const family = glyphFamilies[n % glyphFamilies.length];
      c.fillText(family[Math.floor(n / glyphFamilies.length) % family.length], 8, y);
    };

    const releaseStrips = () => {
      strips.forEach((strip) => { strip.canvas.width = strip.canvas.height = 0; });
      strips = [];
    };

    const makeStrip = (size: number, brightness: number): Strip => {
      const length = Math.round(28 + Math.random() * 34 + h / 45);
      const surface = document.createElement("canvas");
      const width = size + 16;
      const height = length * size + 16;
      surface.width = Math.ceil(width * ratio);
      surface.height = Math.ceil(height * ratio);
      const context = surface.getContext("2d")!;
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.font = `${size}px monospace`;
      context.textBaseline = "top";
      const strip: Strip = {
        canvas: surface,
        context,
        size,
        length,
        width,
        height,
        brightness,
        seed: Math.floor(Math.random() * 10000),
        nextMutation: performance.now() + Math.random() * 300,
        lastUsedFrame: -1,
        alpha: Array.from({ length }, (_, j) =>
          Math.min(1, Math.pow(1 - j / length, 1.35) * brightness + (j === 0 ? 0.2 : 0))),
      };
      // Bake the bright leading halo once; never run shadowBlur in the frame loop.
      if (!light && brightness > 0.5) {
        const glow = context.createRadialGradient(width / 2, height - size / 2 - 8, 0, width / 2, height - size / 2 - 8, size);
        glow.addColorStop(0, "#8affbd66");
        glow.addColorStop(1, "#8affbd00");
        context.fillStyle = glow;
        context.fillRect(0, height - size * 2 - 8, width, size * 2 + 8);
      }
      for (let j = 0; j < length; j++) paintCell(strip, j, 0);
      strips.push(strip);
      return strip;
    };

    const syncRegionCanvases = () => {
      regions = computeVisibleRegions(w, h, ratio, cullOccluded ? occluder : null);
      for (let i = 0; i < slots.length; i++) {
        const slot = slots[i];
        const region = regions[i];
        if (!region || region.w <= 0 || region.h <= 0) {
          slot.canvas.style.display = "none";
          if (slot.canvas.width !== 0 || slot.canvas.height !== 0) {
            slot.canvas.width = slot.canvas.height = 0;
          }
          continue;
        }
        const pxW = Math.max(1, Math.round(region.w * ratio));
        const pxH = Math.max(1, Math.round(region.h * ratio));
        slot.canvas.style.display = "block";
        slot.canvas.style.left = `${region.x}px`;
        slot.canvas.style.top = `${region.y}px`;
        slot.canvas.style.width = `${region.w}px`;
        slot.canvas.style.height = `${region.h}px`;
        if (slot.canvas.width !== pxW || slot.canvas.height !== pxH) {
          slot.canvas.width = pxW;
          slot.canvas.height = pxH;
        }
        slot.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      }
    };

    const renderFrame = (dt: number, now: number, advance: boolean) => {
      if (w <= 0 || h <= 0 || regions.length === 0) return;
      const still = reduced();
      const departureProgress = departure.current === null ? 0 : Math.min(1, (now - departure.current) / 2800);
      frameTick++;

      if (advance && !still) {
        for (const strip of strips) {
          if (strip.lastUsedFrame < frameTick - 2) continue;
          if (now < strip.nextMutation) continue;
          strip.nextMutation = now + 130 + strip.seed % 190;
          const tick = Math.floor(now / (130 + strip.seed % 190));
          // Flicker a few cells, not the entire column. Cached tails and halos
          // remain untouched while all columns continue moving smoothly.
          for (let k = 0; k < 3; k++) {
            const j = 1 + (tick * 13 + k * 17 + strip.seed) % (strip.length - 1);
            paintCell(strip, j, tick);
          }
        }
        for (const d of drops) {
          d.y += d.speed * dt * (1 + departureProgress * departureProgress * 7);
          const s = d.strip;
          if (departure.current === null && d.y - s.length * s.size > h) {
            d.y = -s.size * 2;
          }
        }
      }

      for (let i = 0; i < regions.length; i++) {
        const region = regions[i];
        const slot = slots[i];
        if (!slot || region.w <= 0 || region.h <= 0) continue;
        const ctx = slot.ctx;
        ctx.clearRect(0, 0, region.w, region.h);

        const rRight = region.x + region.w;
        const rBottom = region.y + region.h;

        for (const d of drops) {
          const s = d.strip;
          const dx = d.x - 8;
          const dy = d.y - (s.length - 1) * s.size - 8;
          const dw = s.width;
          const dh = s.height;

          if (dx + dw <= region.x || dx >= rRight || dy + dh <= region.y || dy >= rBottom) {
            continue;
          }

          s.lastUsedFrame = frameTick;

          // Dissolve cached columns at different times, without regenerating glyphs
          // or adding another full-screen canvas during the route handoff.
          const dissolveStart = 0.08 + (s.seed % 100) / 100 * 0.3;
          const dissolve = Math.max(0, Math.min(1, (departureProgress - dissolveStart) / 0.6));
          ctx.globalAlpha = d.alpha * (1 - dissolve * dissolve * (3 - 2 * dissolve));

          const visLeft = Math.max(dx, region.x);
          const visTop = Math.max(dy, region.y);
          const visRight = Math.min(dx + dw, rRight);
          const visBottom = Math.min(dy + dh, rBottom);
          const visW = visRight - visLeft;
          const visH = visBottom - visTop;
          if (visW <= 0 || visH <= 0) continue;

          if (visW >= dw - 0.01 && visH >= dh - 0.01) {
            ctx.drawImage(s.canvas, dx - region.x, dy - region.y, dw, dh);
          } else {
            ctx.drawImage(
              s.canvas,
              (visLeft - dx) * ratio,
              (visTop - dy) * ratio,
              visW * ratio,
              visH * ratio,
              visLeft - region.x,
              visTop - region.y,
              visW,
              visH,
            );
          }
        }
        ctx.globalAlpha = 1;
      }
    };

    const resize = () => {
      const nextRatio = Math.min(devicePixelRatio || 1, 1.5);
      if (w === container.clientWidth && h === container.clientHeight && ratio === nextRatio) return;
      w = container.clientWidth;
      h = container.clientHeight;
      ratio = nextRatio;
      syncRegionCanvases();
      releaseStrips();
      const poolSize = cullOccluded ? 8 : 12;
      // A bounded pool keeps GPU memory independent of the number of columns.
      drops = [
        { spacing: 14, size: 10, speed: 38, brightness: 0.32 },
        { spacing: 18, size: 13, speed: 68, brightness: 0.58 },
        { spacing: 24, size: 16, speed: 105, brightness: 0.88 },
      ].flatMap((layer, depth) => {
        const pool = Array.from({ length: poolSize }, () => makeStrip(layer.size, layer.brightness));
        return Array.from({ length: Math.ceil(w / layer.spacing) }, (_, i) => {
          const strip = pool[Math.floor(Math.random() * pool.length)];
          const x = i * layer.spacing + depth * 5;
          return {
            x,
            strip,
            y: Math.random() * (h + strip.length * strip.size),
            speed: layer.speed * (0.7 + Math.random() * 0.7),
            alpha: 1 - 0.46 * Math.exp(-Math.pow((x - w * 0.5) / Math.max(1, w * 0.25), 4)),
          };
        });
      });
      renderFrame(0, performance.now(), false);
      schedule();
    };

    const draw = (now: number) => {
      frame = 0;
      if (document.hidden) return;
      const minInterval = windowFocused ? 1000 / 30 - 1 : 1000 / 12 - 1;
      if (last && now - last < minInterval) {
        frame = requestAnimationFrame(draw);
        return;
      }
      const dt = last ? Math.min((now - last) / 1000, 0.1) : 0;
      last = now;
      renderFrame(dt, now, true);
      if (!reduced()) frame = requestAnimationFrame(draw);
    };

    function schedule() {
      cancelAnimationFrame(frame);
      last = 0;
      if (!document.hidden) frame = requestAnimationFrame(draw);
    }

    const onFocusChange = () => {
      windowFocused = typeof document.hasFocus === "function" ? document.hasFocus() : true;
    };

    const unsubscribeOccluder = cullOccluded
      ? subscribeBackgroundOccluder((nextRect) => {
          occluder = nextRect;
          if (w > 0 && h > 0 && ratio > 0) {
            syncRegionCanvases();
            renderFrame(0, performance.now(), false);
          }
        })
      : () => {};

    const ro = new ResizeObserver(resize);
    const motionObserver = new MutationObserver(() => {
      const nextLight = document.documentElement.dataset.theme === "light";
      if (light !== nextLight) {
        light = nextLight;
        ratio = 0;
        resize();
      }
      schedule();
    });
    motionObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-tron-motion-policy", "data-theme"],
    });
    ro.observe(container);
    resize();
    document.addEventListener("visibilitychange", schedule);
    media.addEventListener("change", schedule);
    window.addEventListener("focus", onFocusChange);
    window.addEventListener("blur", onFocusChange);

    return () => {
      cancelAnimationFrame(frame);
      unsubscribeOccluder();
      ro.disconnect();
      motionObserver.disconnect();
      document.removeEventListener("visibilitychange", schedule);
      media.removeEventListener("change", schedule);
      window.removeEventListener("focus", onFocusChange);
      window.removeEventListener("blur", onFocusChange);
      releaseStrips();
      for (const slot of slots) {
        slot.ctx.clearRect(0, 0, slot.canvas.width, slot.canvas.height);
        slot.canvas.width = slot.canvas.height = 0;
      }
    };
  }, [active, cullOccluded]);

  return (
    <div ref={containerRef} className="pointer-events-none absolute inset-0 overflow-hidden" aria-hidden="true">
      <canvas ref={canvas0Ref} className="absolute opacity-30" style={{ display: "none" }} aria-hidden="true" />
      <canvas ref={canvas1Ref} className="absolute opacity-30" style={{ display: "none" }} aria-hidden="true" />
    </div>
  );
}
