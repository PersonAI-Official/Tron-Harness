// Shared by the sandboxed Electron startup document and the React entry page.
// Keep this function self-contained so Electron can serialize it into its data URL.
export function mountEntryArtwork(canvas, { animated = true } = {}) {
  const context = canvas.getContext("2d");
  if (!context) return () => {};
  const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
  const colorScheme = matchMedia("(prefers-color-scheme: dark)");
  const pointer = { x: 0, y: 0, targetX: 0, targetY: 0 };
  let width = 0;
  let height = 0;
  let primary = "";
  let dark = false;
  let frame = 0;
  let lastFrame = 0;
  let elapsed = 0;
  let previousTime = 0;

  // All strands share the same samples along the fabric. Compute the twist
  // and ripple once per column per frame, then project each fiber at offset v.
  let columns = [];
  let scale = 0;
  function updateColumns(time) {
    const phase = 0.7 + Math.sin(time * 0.17) * 0.32 + pointer.x * 0.25;
    for (const column of columns) {
      const { u } = column;
      const twist = u * 3.2 + phase;
      column.dx = 0.08 * Math.sin(u * 2.2 + time * 0.12);
      column.y = 0.15 * Math.sin(u * 2.7 - time * 0.18) - 0.16 * u +
        pointer.y * 0.06 * column.pointerWeight;
      column.dy = 0.28 * Math.cos(twist);
      column.ripple = Math.sin(u * 5 - time * 0.45) * 0.025;
      column.z = 0.11 * Math.cos(u * 2.6 + time * 0.17);
      column.dz = 0.4 * Math.sin(twist);
    }
  }

  function strand(v, reverse = false) {
    const rippleWeight = 1 - v * v;
    for (let step = 0; step < columns.length; step++) {
      const column = columns[reverse ? columns.length - 1 - step : step];
      const projection = scale * 2.8 / (2.8 - column.z - v * column.dz);
      const x = width * 0.59 + (column.x + v * column.dx) * projection;
      const y = height * 0.71 + (column.y + v * column.dy + column.ripple * rippleWeight) * projection;
      if (step === 0 && !reverse) context.moveTo(x, y);
      else context.lineTo(x, y);
    }
  }

  function draw(time) {
    updateColumns(time);
    context.clearRect(0, 0, width, height);
    const wash = context.createLinearGradient(
      width * 0.15,
      height,
      width,
      height * 0.25
    );
    wash.addColorStop(0, "transparent");
    wash.addColorStop(0.55, primary);
    wash.addColorStop(1, "transparent");
    context.fillStyle = wash;
    context.globalAlpha = dark ? 0.045 : 0.035;
    context.beginPath();
    strand(-1);
    strand(1, true);
    context.closePath();
    context.fill();

    context.strokeStyle = wash;
    const count = width < 600 ? 42 : 66;
    for (let line = 0; line < count; line++) {
      const v = (line / (count - 1)) * 2 - 1;
      context.globalAlpha = (dark ? 0.36 : 0.3) + Math.abs(v) * 0.13;
      context.lineWidth = line === 0 || line === count - 1 ? 1.25 : 0.7;
      context.beginPath();
      strand(v);
      context.stroke();
    }
    context.globalAlpha = 1;
  }

  function animate(timestamp) {
    frame = 0;
    if (document.hidden || reducedMotion.matches || !animated) return;
    if (timestamp - lastFrame >= 1000 / 30) {
      // Advance only while visible, so resuming never makes the fabric jump.
      elapsed += previousTime
        ? Math.min(timestamp - previousTime, 50) / 1000
        : 0;
      previousTime = timestamp;
      lastFrame = timestamp;
      pointer.x += (pointer.targetX - pointer.x) * 0.045;
      pointer.y += (pointer.targetY - pointer.y) * 0.045;
      draw(elapsed);
    }
    frame = requestAnimationFrame(animate);
  }

  function resume() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    previousTime = 0;
    pointer.x = pointer.y = 0;
    draw(elapsed);
    if (animated && !reducedMotion.matches && !document.hidden)
      frame = requestAnimationFrame(animate);
  }

  function resize() {
    width = innerWidth;
    height = innerHeight;
    scale = Math.min(width * 0.6, height * 1.15);
    const samples = width < 600 ? 64 : 100;
    if (columns.length !== samples + 1) {
      columns = Array.from({ length: samples + 1 }, (_, step) => {
        const u = (step / samples) * 2.6 - 1.3;
        return { u, x: u * 1.2, pointerWeight: Math.cos(u * 2), dx: 0, y: 0, dy: 0, ripple: 0, z: 0, dz: 0 };
      });
    }
    // Render the background canvas at 1x to reduce startup memory/fill-rate peak;
    // DOM text and buttons still render at native display resolution.
    canvas.width = Math.max(1, Math.round(width));
    canvas.height = Math.max(1, Math.round(height));
    context.setTransform(1, 0, 0, 1, 0, 0);
    readPalette();
    resume();
  }

  function readPalette() {
    const style = getComputedStyle(canvas);
    const nextPrimary = style.getPropertyValue("--entry-primary").trim();
    const nextDark = style.colorScheme === "dark";
    if (nextPrimary === primary && nextDark === dark) return false;
    primary = nextPrimary;
    dark = nextDark;
    return true;
  }

  const move = (event) => {
    pointer.targetX = (event.clientX / width) * 2 - 1;
    pointer.targetY = (event.clientY / height) * 2 - 1;
  };
  const leave = () => {
    pointer.targetX = pointer.targetY = 0;
  };
  addEventListener("resize", resize);
  addEventListener("pointermove", move, { passive: true });
  document.addEventListener("pointerleave", leave);
  document.addEventListener("visibilitychange", resume);
  reducedMotion.addEventListener("change", resume);
  colorScheme.addEventListener("change", resize);
  // The React skin may finish loading after the first frame. Refresh colors
  // without restarting the fabric or retaining the pre-theme fallback palette.
  const themeObserver = new MutationObserver(() => {
    if (readPalette()) draw(elapsed);
  });
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-skin", "class", "style"],
  });
  resize();
  return () => {
    if (frame) cancelAnimationFrame(frame);
    removeEventListener("resize", resize);
    removeEventListener("pointermove", move);
    document.removeEventListener("pointerleave", leave);
    document.removeEventListener("visibilitychange", resume);
    reducedMotion.removeEventListener("change", resume);
    colorScheme.removeEventListener("change", resize);
    themeObserver.disconnect();
  };
}
