---
name: tron-theme-spec
description: Create, modify, and package Tron skin.json or ZIP theme packs covering Tron controls, shared Agent UI Chat, Composer, A2UI and motion, theme decorations, and loading boundaries. Use when creating themes, adjusting component appearance, or troubleshooting import/loading issues.
metadata:
  version: 1.3.3
---

# Tron Theme Specification and Authoring

Deliver JSON or ZIP theme packs ready to be imported from "Settings -> Appearance" or installed from the online theme marketplace. Follow the user's requested style, mode, and assets; every theme must provide both light and dark palettes. Do not modify Tron source code to create a normal theme pack.

Scripts require Python 3.9+ using only the standard library. The `scripts/` paths below are relative to the directory containing this `SKILL.md`; resolve them to absolute paths under that directory when executing, and use the user's project path for outputs.

## Scope and the Agent UI Theme Skill

This skill covers only Tron-importable theme packs. It does not maintain `@personai/agent-ui-*` source code and does not replace the full theme contract in the framework's `eliteforge-agent-ui-theme` skill. [agent-ui.md](references/agent-ui.md) is the trimmed Tron-consumer guide: it lists only public variables, hooks, and motion boundaries available to theme authors. Source entry points, defaults, React/Vue parity, package exports, and release maintenance for Chat, Composer, A2UI, Motion, and Terminal remain governed by `eliteforge-agent-ui-theme` and the target Agent UI source code; when they conflict, actual source and package exports take precedence.

## Output Path

1. Prefer the theme source directory explicitly specified by the user.
2. Otherwise, create the source directory at `themes/<theme-id>/` in the current user project; never write into the capability pack installation cache.
3. The main file is `skin.json` inside the source directory, with assets placed alongside it. By default, generate the ZIP as `<theme-id>.zip` next to the source directory, or use the explicitly specified output path. Create parent directories and refuse to overwrite existing artifacts; make subsequent edits in the source directory.

## Workflow

1. Read [format-and-loading.md](references/format-and-loading.md) to confirm protocol version, package format, assets, and loading limits.
2. Run `scripts/theme_pack.py init <dir> --id <lowercase-unique-id> --name <name>` to scaffold a theme containing both light and dark palettes. The script locates templates relative to the skill directory, independent of the working directory. Built-in IDs `default`, `brand`, `matrix` and retired IDs `light`, `matrix-dark`, `matrix-particles` cannot be used for new themes.
3. When authoring borders, vines, petals, or standalone animations, read [effect-anchors.md](references/effect-anchors.md) and use component `data-theme-anchor` decoration layers; `data-theme-part` is only for regular CSS visual targeting and does not automatically create decoration layers. Do not set positioning or dimensions on business components. When styling chat, composer, A2UI, Q&A, charts, or motion, read [agent-ui.md](references/agent-ui.md) together with [tokens.md](references/tokens.md) to pick current public variables. Set global surface, foreground, and accent colors first, then refine buttons, inputs, and table rows.
4. Stable hooks available on capability and extension configuration pages are `capability-packs-page`, `capability-center-card`, `capability-pack-detail-page`, `capability-configuration-page`, and `capability-extension-tabs`, with local text-color variables `--tron-capability-effective-fg`, `--tron-capability-inactive-fg`, and `--tron-capability-provider-fg`. Legacy hooks such as `capability-pack-card`, `capability-implementation`, and `capability-provider` are no longer declared by the current pages and must not be used as active interfaces.
5. Place images and fonts under `assets/` inside the pack. Prefer offline ZIP packs; a standalone `skin.json` is fine for color-only themes. Remote backgrounds and fonts support HTTPS only, and remote fonts require CORS; CSS must live inside the pack and cannot reference remote files. Never write raw local user paths into the manifest.
6. Run `python3 scripts/theme_pack.py validate <dir-or-zip-or-json>`. Fix all errors; verify warnings about unknown variables, and never treat unconsumed variables as implemented effects. The script does not render CSS, so also review readability, button states, selected row states, chat Markdown, Composer, QuestionCard, and charts. Tron and shared Agent UI use separate control variable prefixes—do not assume `--tron-*` automatically affects A2UI.
7. Run `python3 scripts/theme_pack.py pack <dir> <output-zip>`. The script packages only the manifest and referenced assets, placing `skin.json` directly at the ZIP root without OS metadata or an outer wrapper directory.
8. When a live Tron instance is available, import or install and select the theme in "Appearance -> Online Themes" with user authorization. Verify independent decorations on repeated cards/chat messages, scrolling and resizing, dialogs, system reduced-motion, button hover/active/focus/disabled states, inputs, striped/hover/selected table rows, Composer, chat history rail, image thumbnails, and dialogs on real pages. Switch back to a built-in theme to verify style cleanup, and refresh to verify persistence. Without a live instance, clearly report that only static validation was performed—do not claim UI verification.
9. Deliver the package file, key palette/component variables, import steps, and validation boundaries. `version` is the package protocol version, fixed at `3`, not the theme release version; when updating theme contents, use a new `id` and keep both palettes.

## Bundled Example

The [Ocean component-level example](assets/ocean-detail/skin.json) is a complete, directly importable palette example demonstrating button states, input focus, table row styles, and a few shared Agent UI variables. To build on an existing theme, copy this directory and change `id`; to start from a minimal palette, use the `assets/light/` or `assets/dark/` templates.

Example sources are maintained in `assets/`; generate ZIPs on demand rather than committing duplicate binary copies. See [format and loading](references/format-and-loading.md#bundled-ocean-example) for validation and packaging commands.

## Shared Agent UI and Motion

- Chat uses `--agent-ui-chat-*-color` external override entry points; Markdown and syntax highlighting use `--agent-ui-markdown-*` and `--agent-ui-syntax-*`. Legacy `--tron-markdown-*` and `--tron-syntax-*` are no longer valid interfaces for the current shared chat.
- Composer uses `--agent-ui-composer-*` and shared control variables with hooks `composer` and `chat-input` on the editor; `--agent-ui-composer-skill-font-size` and `--agent-ui-composer-skill-max-width` no longer have any effect. Chat history rail uses `--agent-ui-chat-history-*`, and image thumbnails use `--agent-ui-chat-image-thumbnail-*`.
- A2UI uses general `--agent-ui-*` controls and `--agent-ui-a2ui-*` specific variables. QuestionCard semantic structure is assembled by the client; themes adjust appearance only without altering question content, lifecycle, or interaction protocol.
- Review chart series, legends, SVG strokes, and threshold states together. Do not rely on internal classes or DOM hierarchy—use public `data-theme-part` hooks.
- Theme variables cannot override host motion policy. Tron currently configures enter duration `180ms`, distance `8px`, and control transition `120ms` explicitly; root-level CSS variables for these parameters are shadowed by configuration priority. The `reduced` preference still keeps a subtle `90ms / 2px` transition, and only `off` disables motion completely. Only parameters not explicitly configured by the host fall back to effect-specific and general variables. Disabling or reducing animations must preserve full content and form drafts.
- Tron terminal reads the `--tron-terminal-*` ANSI palette; shared Agent UI terminal `--ai-terminal-*` semantic variables are not consumed by Tron and must not be mixed.

## Fine-Grained Control

- Buttons independently control `primary`, `secondary`, `outline`, `ghost`, `destructive`, and `link` backgrounds, foregrounds, borders, hover states, and active states. Component variables do not need to change the global accent color.
- Table rows independently control normal, striped, hover, selected, and focus states, row height, cell padding, and dividers. Pinned columns follow the background of their row.
- Sidebar session status borders expose `[data-theme-part="app-sidebar-session-item"]` with `data-session-status` (`waiting-approval`, `waiting-answer`, `running`, `error`, `completed-unread`, `background-tasks`, `completed-read`), `data-session-unread="true"`, and `data-session-status-style` (`cyber-arc` or `classic`). Customize colors, widths, glows, and spin durations with `--tron-session-status-*` variables in `skin.json`, or override `::before` visual backgrounds and `@keyframes` in version 3 `resources.css` (see [tokens.md](references/tokens.md#sidebar-session-status-borders)). Keep `completed-read` borderless and avoid overriding layout or `padding` on the row.
- Version 3 supports validated in-pack CSS using ordinary CSS selectors to override matching components on Tron web pages, `data-theme-effect-layer="global"` to cover the viewport, or `app-shell`, `sidebar`, `page`, `panel`, `card`, `chat`, `chat-message`, and `dialog` to attach decorations to individual component instances (see effect-anchors reference). Dimensions, spacing, and layout properties of business components are protected; only standard effect selectors may use restricted positioning and sizing. CSS cannot reference external assets, scripts, `@import`, nested rules, or non-allowlisted CSS functions. JSON cannot match individual business record IDs.
- `resources.background` applies to both the workbench and settings pages; when the user enables a custom background effect or image in "Appearance", the host hides the skin background. `--tron-sidebar-bg-opacity` and `--tron-sidebar-bg-blur` belong to local sidebar preferences and are overridden by the host; do not put them into a theme pack pretending they take effect.
- Preserve clear distinctions between error, warning, and success states; keep body and disabled text readable. Use HEX/RGB for terminal and graph colors; keep monospace fonts for code and terminals. Do not force backgrounds onto every content panel.
- Do not automatically install into a running backend's disk directory or edit `active.json`. Normal delivery goes through "Appearance" import or "Online Themes" installation; see format-and-loading reference for file-mode limits and recovery.
