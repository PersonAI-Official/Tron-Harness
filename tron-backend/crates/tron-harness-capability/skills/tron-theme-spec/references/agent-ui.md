# Shared Chat, Composer, A2UI, and Motion

Tron installs `@personai/agent-ui-*` public packages from npm; the current repository depends on `1.0.0-preview.49`, as specified by the unified version in `tron-frontend/package.json`. Theme packs can write colors and control variables into `variants.light`, `variants.dark`, or `layout` inside `skin.json`; for targeted appearance overrides, use version 3 in-pack CSS. The shared packages only render components, while skin installation, asset loading, CSS scoping, and cleanup are managed by Tron.

This document describes only the public interfaces consumed by Tron. React/Vue source code, defaults, package exports, the full variable catalog, and release maintenance belong to `eliteforge-agent-ui-theme` and the Agent UI repository; this file does not replace that contract.

## Variable Ownership and Precedence

```text
Light / Dark base
  └─ skin.json variants -> layout -> asset fonts/backgrounds
       ├─ --tron-*                  Tron Button / Input / Table / pages
       ├─ --agent-ui-chat-*-color   Shared chat color entry points
       ├─ --agent-ui-markdown-*     Markdown
       ├─ --agent-ui-syntax-*       Syntax highlighting
       ├─ --agent-ui-composer-*     Composer
       └─ --agent-ui-* / --agent-ui-a2ui-*  Common controls and A2UI

Effect-specific config -> host general config -> effect-specific CSS variable -> general CSS variable -> default
```

`--color-*` tokens act as semantic fallbacks for unified backgrounds, text, focus, and error/warning/success colors. Tron button variables do not control shared A2UI buttons; check both separately.

The Chat root generates local derived tokens such as `--agent-ui-chat-surface` and `--agent-ui-chat-text`. Root-level themes should set external entry points such as `--agent-ui-chat-surface-color`, `--agent-ui-chat-text-color`, `--agent-ui-chat-border-color`, and `--agent-ui-chat-primary-color`; overriding derived tokens directly on an ancestor can be shadowed by local declarations.

Shared Markdown uses `--agent-ui-markdown-*` and `--agent-ui-syntax-*`. Legacy `--tron-markdown-*` and `--tron-syntax-*` no longer control the current shared Chat, and internal aliases such as `--fgColor-*` are not stable interfaces.

Fonts can use `--agent-ui-font` and `--font-sans`; `resources.font` is loaded by Tron and applied as the host font. `--tron-system-font-size` and shared `--agent-ui-system-font-size` belong to user font-size preferences and should not be disguised as component font sizes in skins. Dedicated statistic font sizes can use their own variables.

## Public Hooks

| `data-theme-part` | Purpose |
| --- | --- |
| `chat` | Entire shared chat container |
| `chat-message-user` / `chat-message-assistant` / `chat-message-system` | User / assistant / system notification messages |
| `chat-history` | Left conversation history index rail |
| `chat-input` | Input editor |
| `chat-image-thumbnail` | User attachment and historical image thumbnails |
| `mcp-elicitation-card` | Shared MCP elicitation confirmation card (`data-mode="form" \| "url"`) |
| `mcp-step-up-auth-card` | Shared MCP `403 insufficient_scope` step-up authorization card |
| `chat-mermaid` | Mermaid diagram container |
| `composer` | Standalone or chat-embedded composer root |
| `a2ui` | A2UI surface root |
| `a2ui-<lowercase-component>` | A2UI component, e.g. `a2ui-questioncard`, `a2ui-chart` |
| `a2ui-question-intro/header/title/navigation/nav-button` | Question intro, title, navigation |
| `a2ui-question-options/option/index/radio/content/arrow` | Question options area |
| `a2ui-question-actions/other/answer/confirm/skip` | Question input and actions |

Slashes in the table denote separate full hook names, e.g. `a2ui-question-title`. On QuestionCard options, `data-selected="true"` indicates selection, and `data-status` on the root indicates lifecycle state. Do not treat status names or internal CSS classes as new business protocols.

`data-theme-part` is a visual targeting hook and does not automatically create effect layers. `data-theme-effect-layer` supports only the names listed in [effect-anchors.md](effect-anchors.md); A2UI hooks cannot be used as arbitrary new effect layer names.

Shared Chat / Composer also declare `data-theme-anchor="chat"`, `"chat-input"`, `"chat-message"`, `"composer"`, and `"dialog"` on host nodes so Tron can mount decoration layers. Sharing a node does not make them interchangeable: effect selectors recognize only `data-theme-effect-layer`, and decoration layers attach only to `data-theme-anchor`.

## Chat, Composer, and History Rail

Public Chat color entry points end in `-color`; the component derives direct tokens internally. Common ones include:

- `--agent-ui-chat-surface-color`, `--agent-ui-chat-surface-muted-color`, `--agent-ui-chat-surface-soft-color`, `--agent-ui-chat-surface-strong-color`
- `--agent-ui-chat-text-color`, `--agent-ui-chat-text-muted-color`
- `--agent-ui-chat-border-color`, `--agent-ui-chat-focus-color`, `--agent-ui-chat-hover-color`
- `--agent-ui-chat-primary-color`, `--agent-ui-chat-on-primary-color`, `--agent-ui-chat-danger-color`

Message action rows, compaction details, and system notices reuse chat body, focus, and spacing variables; regular messages and streaming Markdown do not add typewriter animations. Do not use `display` in a theme to alter visibility policies for message actions or the history rail.

The conversation history rail sits in the existing left margin of the chat; themes should not inflate body or input padding to make room for it. Variables:

| Variable | Default / Purpose |
| --- | --- |
| `--agent-ui-chat-history-inset` | `2px`, distance from the chat left edge |
| `--agent-ui-chat-history-hit-width` | `16px`, transparent click hit area width |
| `--agent-ui-chat-history-step` | `12px`, turn spacing / button height |
| `--agent-ui-chat-history-dot-size` | `3px`, dot diameter and vertical bar width |
| `--agent-ui-chat-history-active-size` | `9px`, active vertical bar height |
| `--agent-ui-chat-history-color` | Secondary text color mixed at 65% opacity |
| `--agent-ui-chat-history-active-color` | Chat text color; can be set to the theme accent |
| `--agent-ui-chat-history-preview-width` | `260px`, also constrained by chat container width |
| `--agent-ui-chat-history-preview-shadow` | `0 4px 16px rgb(0 0 0 / 10%)` |
| `--agent-ui-chat-history-preview-font-size` | `13px`, prompt summary font size |
| `--agent-ui-chat-history-preview-detail-font-size` | `12px`, reply summary font size |

Image attachments and structured historical images render as compact thumbnails by default and open the full image in a preview overlay on click. Variables:

| Variable | Default |
| --- | --- |
| `--agent-ui-chat-image-thumbnail-width` | `112px` |
| `--agent-ui-chat-image-thumbnail-height` | `80px` |
| `--agent-ui-chat-image-thumbnail-radius` | `10px` |

In batches or on narrow screens, thumbnails wrap automatically; user messages are right-aligned, while assistant and system messages do not use this grouping. Do not rewrite image URLs, alter preview behavior, or pass thumbnail sizes to the model via CSS.

The Composer root hook is `data-theme-part="composer"` / `data-theme-anchor="composer"`, and the editor retains `chat-input`. Both standalone and chat-embedded composers share `packages/composer-core/src/styles.css`, so test both. Prefer reusing `--agent-ui-control-height`, `--agent-ui-control-padding`, `--agent-ui-control-radius`, `--agent-ui-control-font-size`, `--agent-ui-gap`, `--agent-ui-panel-padding`, and `--agent-ui-panel-radius` for sizing, spacing, and typography; composer-specific tokens use `--agent-ui-composer-*`:

- Layout and sizing: `--agent-ui-composer-min-height`, `--agent-ui-composer-editor-min-height`, `--agent-ui-composer-padding`, `--agent-ui-composer-radius`, `--agent-ui-composer-row-gap`, `--agent-ui-composer-inline-gap`
- Controls and icons: `--agent-ui-composer-icon-size`, `--agent-ui-composer-icon-control-size`, `--agent-ui-composer-button-padding`, `--agent-ui-composer-focus-width`, `--agent-ui-composer-focus-offset`
- Attachments and queues: `--agent-ui-composer-attachment-height`, `--agent-ui-composer-attachment-radius`, `--agent-ui-composer-file-width`, `--agent-ui-composer-file-padding`, `--agent-ui-composer-image-width`, `--agent-ui-composer-queue-max-height`
- Menus and suggestions: `--agent-ui-composer-menu-max-height`, `--agent-ui-composer-menu-padding`, `--agent-ui-composer-menu-radius`, `--agent-ui-composer-suggestion-padding`
- Typography and states: `--agent-ui-composer-font-size`, `--agent-ui-composer-meta-font-size`, `--agent-ui-composer-disabled-opacity`, `--agent-ui-composer-hover-brightness`

Skill pills inherit the editor's font and sizing to keep cursor alignment accurate; legacy `--agent-ui-composer-skill-font-size` and `--agent-ui-composer-skill-max-width` no longer take effect. Composer does not assign default colors on its root to avoid shadowing ancestor inheritance; do not redundantly assign them just to list every variable.

## A2UI and Q&A

Prefer reusing shared tokens such as `--agent-ui-control-height`, `--agent-ui-control-padding`, `--agent-ui-control-radius`, `--agent-ui-control-font-size`, `--agent-ui-font`, `--agent-ui-gap`, `--agent-ui-panel-padding`, and `--agent-ui-panel-radius`. A2UI-specific styling uses `--agent-ui-a2ui-*`, with base colors falling back to `--color-*`.

QuestionCard is composed consistently by the client and shared by native Q&A and Agent Catalog. Default padding is `0.75rem`, option titles and descriptions are left-aligned, and the bottom input supports multiple lines. Themes should adjust appearance only while preserving navigation, other-answer input, confirm, skip, disabled, and completed-history states.

The following entries can be placed in the corresponding `skin.json` maps without CSS bypassing layout protection:

```json
{
  "variants": {
    "light": {
      "--agent-ui-chat-surface-color": "#f8fbff",
      "--agent-ui-chat-text-color": "#15283f",
      "--agent-ui-a2ui-color-card-border": "#cbd8e8",
      "--agent-ui-a2ui-chart-color-1": "#245b8a",
      "--agent-ui-a2ui-chart-color-2": "#28744c"
    }
  },
  "layout": {
    "--agent-ui-control-radius": "8px",
    "--agent-ui-a2ui-questioncard-padding": "0.75rem",
    "--agent-ui-a2ui-statistic-value-font-size": "2rem"
  }
}
```

A2UI form response areas provide `--agent-ui-a2ui-form-background`, `--agent-ui-a2ui-form-padding`, `--agent-ui-a2ui-form-gap`, `--agent-ui-a2ui-form-max-width`, `--agent-ui-a2ui-form-radius`, and `--agent-ui-a2ui-surface-max-width`; they shrink to container width on narrow viewports. Do not break responsive layouts with fixed widths.

## Charts and Statistics

Charts, sparklines, and legends share `--agent-ui-a2ui-chart-color-1` through `-5`, and threshold bar success/warning/error colors must remain distinguishable. SVG styling includes `--agent-ui-a2ui-chart-stroke-width`, `--agent-ui-a2ui-chart-point-radius`, `--agent-ui-a2ui-chart-label-font-size`, and related tokens. Coordinates belong to data and must not be altered by themes.

Inspect real computed styles and SVG stroke/fill rather than only checking that variables appear in CSS. Statistic values, titles, legends, and collapsible summaries must remain legible in both light and dark modes and on narrow screens.

## Motion Boundaries

Tron uses `TronMotionProvider` and host-maintained React Bits adapters. User preferences are `system`, `reduced`, and `off`; skins neither alter preferences nor bundle JavaScript animation libraries.

Shared parameters include `--agent-ui-motion-duration/delay/distance/intensity/easing`, `enter-*` and `fade-*` overrides, plus `transition-duration`, `spin-duration`, `pulse-duration`, and `pulse-easing`. See `tokens.json` for exact spellings.

Tron currently configures `duration=180`, `distance=8`, and `transitionDuration=120` explicitly, which take precedence over effect-specific and general CSS variables; only parameters not explicitly configured by the host read effect-specific variables and then general variables. Themes must not promise that changing a general duration variable alone changes current Tron enter animations.

The `reduced` preference is not completely static: Tron's adapter still plays a subtle enter effect at `90ms`, `2px`, and intensity `0.35`; only `off` disables effects. Shared controls in Portals inherit the same policy via `data-tron-motion-policy`. Themes must not override that policy or replay animations by remounting forms; disabling or reducing motion must preserve full content, drafts, and usability.

QuestionCard / ApprovalCard enter transitions, question switching, Tabs, and Accordion/Collapsible follow the shared policy; normal historical messages and streaming Markdown do not add typewriter animations. Effect layers independently respect system reduced-motion; do not promise that one switch governs in-pack CSS decorations, shared Motion, and Portal motion identically.

## Terminal

Tron uses the `@personai/agent-ui-terminal` renderer directly, but maps only the ANSI palette to `--tron-terminal-*` and passes it to xterm via `themeTokens.ansi`; it does not consume the shared package's `--ai-terminal-*` semantic variables. When authoring Tron themes, modify only `--tron-terminal-*`; use `--ai-terminal-*`, `TerminalThemeTokenOverrides`, `setThemeTokens()`, and `refreshTheme()` only when maintaining Agent UI's terminal theme itself.

## Validation and Maintenance

Run `theme_pack.py validate` for static checks. In the real UI, inspect main chat, side chat, detached windows, unanswered/answered QuestionCard, approvals, charts/legends, statistics, standalone and embedded Composer, history rail, image thumbnails, input focus, and narrow viewports. When switching themes dynamically, confirm drafts are preserved, completed historical cards do not replay animations, controls remain usable when motion is reduced or off, and switching back to a built-in theme clears previous overrides.

When updating this reference and `tokens.json`, verify against Agent UI source files `packages/chat-{react,vue}/src/styles.css`, `packages/chat-core/src/history-rail.css`, `packages/chat-core/src/mcp-cards.css`, `packages/chat-theme/src/`, `packages/composer-core/src/styles.css`, `packages/a2ui-core/`, `packages/motion-core/`, `packages/terminal/`, as well as `docs/a2ui-theme.md`, `docs/a2ui-theme-tokens.json`, `docs/composer-theme.md`, `docs/composer-theme-tokens.json`, `docs/motion.md`, `docs/motion-tokens.json`, and `docs/integration-guide.md`; then cross-check Tron's actual dependency version and host configuration. Those paths are relative to the Agent UI repository, not the installed skill directory.
