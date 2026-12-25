# Component Edge Decorations and Animations

Theme packs use `version: 3` and `resources.css`. Tron creates the decoration layers; authors supply only CSS and in-pack assets without injecting HTML, scripts, or changing component layout.

## Anchors and Effect Layers

Tron business components declare only `data-theme-anchor="name"`; `[data-theme-effect-layer="name"]` is the theme CSS selector that targets the decoration layer created by Tron inside that instance. They are not the same attribute:

- `data-theme-part` is a visual targeting hook for regular CSS and does not create decoration layers.
- `data-theme-anchor` determines where a decoration layer is mounted.
- `data-theme-effect-layer` determines which decoration layers a CSS selector can match.

| Effect Layer Name | Coverage |
| --- | --- |
| global | Entire web viewport, fixed to the window edges |
| app-shell | Workbench, settings, account selection, and outer shells |
| sidebar | Workbench desktop/mobile sidebar and settings navigation |
| page | Visible content area of workbench or settings pages |
| panel | Right/bottom panels, table containers, task board columns, workspace panels |
| card | Common cards, metric cards, task cards, Agent cards, theme cards; each independent |
| chat | Shared chat panel, reused by main chat, side chat, and detached windows |
| chat-message | Each user/assistant message bubble; grows with streaming content |
| dialog | Dialog/Sheet overlays; mounts and unmounts with the overlay |

These are a closed set of public semantic names; themes cannot register arbitrary names or bind to business record IDs. Custom Canvas internals, external web pages, and OS windows do not provide these DOM anchors. Anchor bounds match the visible area of the component; overflowing decoration is clipped, so do not rely on bleeding across adjacent cards.

Workbench/settings shells, sidebars, page bodies, right/bottom panels, SurfaceCard / MetricCard / Card, table containers, Dialog/Sheet, custom confirm/edit modals, task board columns and cards, Agent cards, theme cards, shared chat panels, and individual messages may provide anchors; new custom components must declare anchors explicitly rather than guessing cards from rounded-corner CSS. External webviews, Canvas internal nodes, PDF pixels, and OS windows are not DOM anchors.

## Corner Vines Example

Place a transparent PNG at `assets/vines-corners.png` under the ZIP root. All `url()` paths are relative to the **ZIP root**, regardless of where the CSS file lives; keep areas outside the corners transparent so content stays unobstructed.

```css
[data-theme-effect-layer="card"]::before,
[data-theme-effect-layer="chat-message"]::before {
  content: "";
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: url("assets/vines-corners.png") center / 100% 100% no-repeat;
  animation: leaves-breathe 6s ease-in-out infinite;
}

[data-theme-effect-layer="panel"]::after {
  content: "";
  position: absolute;
  inset: 0;
  box-shadow: inset 0 0 12px #36784c33;
}

@keyframes leaves-breathe {
  from { opacity: 0.65; }
  to { opacity: 1; }
}
```

Each instance gets one real layer plus `::before` and `::after` pseudo-elements, allowing distinct animations, delays, and directions. Use `global` for window-wide border decorations. The browser automatically namespaces keyframe names with the theme ID to prevent collisions across themes.

Using `[data-theme-effect-layer]` without a value matches all defined layer types and should be used cautiously; do not widen scope with `*`, descendant/sibling combinators, `:is()`, or `:has()`.

## Permissions and Lifecycle

- Use the full selector `[data-theme-effect-layer="name"]`, optionally followed by `::before` or `::after`. Every item in a comma-separated list must be a valid effect selector.
- Descendant/sibling selectors, `:is()`, `:has()`, and state pseudo-classes are not supported for targeting effect layers; ordinary business CSS continues to use regular visual properties.
- Effect-only properties: `position` (`absolute` only), `inset / inset-block / inset-inline / top / right / bottom / left`, `width / height / min-width / min-height / max-width / max-height`, `transform-origin`, and `pointer-events` (`none` only). `z-index`, layout, margin, and pointer interaction remain locked.
- Keyframes may animate visual properties only—use `transform` and `opacity`, not position or size. `!important`, external/data URLs, `@import`, scripts, and HTML are forbidden; images and fonts follow the package asset validation rules.
- Host layout, clipping containers, and stacking order are managed by Tron. Decoration viewports use `position: fixed` (`global`) or `absolute` (component), `overflow: clip`, `contain: strict`, `pointer-events: none`, `aria-hidden`, and `inert`; statically positioned hosts temporarily receive a positioning context that is restored on cleanup.
- Layers never participate in layout, never capture input, and are ignored by screen readers; avoid heavy textures that obscure content or focus rings.
- When system reduced-motion is enabled, animations and transitions stop on all effect layers and pseudo-elements while static decorations remain.
- Tron creates decorations only for layer types referenced in the CSS. Added/removed components mount/clean up decorations automatically and follow scrolling, panel resizing, and window resizing. Switching themes clears old nodes, listeners, and resources; canceling preview restores the active theme.
- ResizeObserver tracks size changes, capturing scroll listeners keep borders aligned inside scroll containers, and MutationObserver batches dynamic mount/unmount updates instead of polling every element per frame.

## Validation

Run `theme_pack.py validate`, then build and validate the ZIP. On real pages check: two or more cards of different sizes, streaming messages growing in height, scrolling lists containing cards, scrolling inside panels, panel resizing, mobile sidebar, closing dialogs, reduced-motion, canceling preview, and switching back to a built-in theme. Confirm buttons remain clickable, keyboard focus works properly, and no horizontal scrollbar appears. Report separately what static validation and live rendering verified.
