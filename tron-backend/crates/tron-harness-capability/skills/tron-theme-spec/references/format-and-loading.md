# Package Format and Loading

## Format

```text
my-theme.zip
├── skin.json
└── assets/
    ├── background.webp
    ├── interface.woff2
    ├── theme.css
    └── scanline.png
```

`skin.json` must sit directly at the ZIP root with no outer wrapper directory. For colors and component sizes only, a standalone JSON file may be imported.

```json
{
  "id": "my-theme",
  "name": "My Theme",
  "version": 3,
  "variants": {
    "light": {
      "--color-background": "#faf9f5",
      "--color-on-surface": "#30302b",
      "--color-primary": "#a84f35",
      "--color-on-primary": "#ffffff"
    },
    "dark": {
      "--color-background": "#262624",
      "--color-on-surface": "#e8e6dc",
      "--color-primary": "#e5a184",
      "--color-on-primary": "#30201a"
    }
  },
  "layout": {
    "--radius": "0.625rem"
  },
  "resources": {
    "background": null,
    "font": null,
    "css": null
  }
}
```

| Field | Rules |
| --- | --- |
| id | 1–64 lowercase ASCII letters, digits, or hyphens; built-in IDs `default` / `brand` / `matrix` and retired IDs `light` / `matrix-dark` / `matrix-particles` cannot be overridden |
| name | Non-empty, at most 120 UTF-8 bytes |
| version | Package protocol version. Fixed at `3`, not the theme release version; v1/v2 packs must add both palettes and upgrade |
| variants.light / variants.dark / layout | Both palettes are required, each with `background`, `on-surface`, `primary`, and `on-primary` `--color-*` tokens; `layout` is optional; variable names match `--[a-z0-9-]+`, max 100 chars; non-empty string values max 512 UTF-8 bytes; max 1024 entries across all three maps |
| resources | Optional `background`, `font`, and `css`. Must be stored inside the ZIP; standalone JSON cannot reference local assets or CSS |
| marketId | Appears only in backend responses, written during marketplace installation; do not put it in `skin.json` (unknown fields are rejected) |

JS, HTML, SVG, audio, and icon replacements are not supported. JSON custom property values reject semicolons, braces, angle brackets, backslashes, `@`, CSS comments, `url()`, and `!important`. `var()`, `calc()`, and `color-mix()` are allowed as long as they avoid forbidden characters and variable cycles; syntax and color contrast still require browser verification.

Local asset paths may contain only ASCII letters, digits, `-_.`, and `/`, up to 240 bytes; empty segments, `.`, `..`, absolute paths, and symlinks are forbidden. Image extensions must be lowercase `png`/`jpg`/`jpeg`/`webp`/`gif`, fonts `woff`/`woff2`/`ttf`/`otf`, and CSS files lowercase `.css`.

CSS may use colors, opacity, borders, shadows, filters, gradients, backgrounds, pseudo-elements, transforms, and animations. Component dimensions and layout are protected; only [standard effect layer selectors](effect-anchors.md) may modify a decoration's own size and positioning (`position: absolute`). Global effect layers cover the Tron web viewport across pages without intercepting clicks; regular selectors may style matching elements across the page. Selectors are automatically scoped under `body[data-tron-app][data-skin="<theme-id>"]`, so `:root`, `html`, and `body` selectors are ineffective—put root variables in `skin.json`. CSS rejects `@import`, script constructs, nested rules, external `url()` targets, and non-allowlisted CSS functions; `url()` may reference only in-pack files relative to the ZIP root. Top-level `@keyframes` are allowed and prefixed with the theme ID; keyframes may animate visual properties only. When system reduced-motion is enabled, animations and transitions stop on all effect layers and pseudo-elements. CSS files are limited to 1 MiB. A valid extension does not guarantee valid content—the browser still loads and decodes assets before activation.

ZIP archives are limited to 20 MiB compressed, 40 MiB uncompressed total, 128 entries, and 256 KiB for `skin.json`. The packager includes only the manifest and referenced assets—never READMEs, OS metadata, or scripts.

## Built-in Themes and Online Marketplace

Built-in themes are returned in fixed order: `default`, `brand`, `matrix`. `matrix` is an active built-in theme; `light`, `matrix-dark`, and `matrix-particles` are retired IDs and cannot be imported or activated. Legacy directories may remain on disk, but listing and activation ignore them.

The "Appearance" page's online theme marketplace uses the unified account service: listing, installation, and activation are proxied by the current backend, so the frontend talks only to local endpoints. Marketplace installation saves the remote ZIP into `skins/<id>/` and writes a read-only `market-source.json`; `marketId` in the response maps installed themes back to marketplace entries. Marketplace installs activate automatically on success; manual imports do not auto-activate.

## Three Delivery Modes

| Mode | Purpose | Loading Requirements |
| --- | --- | --- |
| JSON only, no assets | Colors, buttons, row styles | Simplest; directly importable |
| ZIP + relative assets | Offline background/font/CSS | Recommended; assets are fetched as Blobs via the current backend |
| JSON/ZIP + HTTPS background/font | Shared remote assets | Requires internet; font servers must allow CORS; no credentials in URLs. CSS does not accept HTTPS URLs |

Local assets are uploaded and saved by the backend, while remote URLs are fetched directly by each frontend without backend caching. `file://`, `data:`, `http://`, and local absolute paths are forbidden.

`resources.background` also depends on local appearance preferences: when a user configures a custom background image or effect, the host hides the skin background, so themes must remain readable without their background image. Fonts are loaded via `FontFace`; remote fonts require CORS.

## Bundled Ocean Example

Source file: [assets/ocean-detail/skin.json](../assets/ocean-detail/skin.json). It requires no images, fonts, or network access and can be imported directly as JSON, or copied, given a new ID, and packaged.

Run from this skill directory (when running elsewhere, resolve script and source paths to absolute paths):

```sh
python3 scripts/theme_pack.py validate assets/ocean-detail
python3 scripts/theme_pack.py pack assets/ocean-detail /your/output/dir/ocean-detail.zip
```

The output ZIP is the delivery artifact; always make subsequent edits in `assets/ocean-detail/`. The packager refuses to overwrite existing outputs, so choose a new filename when rebuilding.

## User Loading

1. Open "Settings -> Appearance".
2. Click "Import Theme" and select the ZIP or JSON file. Import installs only without auto-activating.
3. Click the theme card. After saving the theme ID, the frontend loads the palette and assets for the current display mode and swaps in the new theme once ready.
4. Alternatively, expand "Online Themes" and install a marketplace entry; marketplace installation activates automatically on success.
5. Check button states, inputs, table rows, Composer, chat history rail, image thumbnails, and dialogs on real pages.
6. Refresh or restart to confirm persistence from the backend. Switch back to the default theme to restore default styling.

Duplicate IDs are rejected on import. When publishing a revision, choose a new ID (e.g. `ocean-v2`) with `version: 3`. The Appearance page supports uninstalling custom and marketplace themes; overwrite-updates and export UI are not currently provided.

## Storage and Multi-Window Sync

```mermaid
sequenceDiagram
  participant U as Appearance Page
  participant B as Backend
  participant D as skins Directory
  participant W as Other Windows
  U->>B: Upload JSON / ZIP
  B->>D: Validate and save id/skin.json and assets
  B-->>U: Install succeeded
  U->>B: PUT active {id}
  B->>D: Atomically write active.json
  B-->>U: Activation succeeded
  U->>B: Read image/font/CSS
  U->>U: Prepare palette for display mode, swap CSS variables and assets
  B-->>W: skin-changed SSE
  W->>B: Read active theme
  W->>W: Load assets and apply
```

The directory is `skins/` beside the backend's `application_config_path`, defaulting to `~/.tron/skins/`. It belongs to the backend instance, not the frontend machine or individual Profiles. Windows connected to the same backend share the active theme; different backends store separately. Color mode is stored locally in `tron.color-mode` (`light` / `dark` / `system`), where `system` tracks OS appearance. Same-origin windows sync mode via `storage` events. Font size is also a client-local preference.

Built-in themes are seeded on first access; missing or corrupted manifests fall back to compiled-in copies. An invalid `active.json` or one pointing to a missing theme falls back to `default`. Normal operation never requires manual edits on disk.

When placing a directory manually during development, the folder name must match `id`. Manual placement does not emit SSE; refresh or refocus to reload the list. Replacing only assets without changing the manifest may hit caches and frontend signatures, so rename the asset file and update the manifest, or re-import under a new ID; hot directory watching is not provided.

Legacy single-palette packs must add `variants.light` and `variants.dark` and upgrade to version 3 before re-importing. Shared CSS should rely on palette variables so it adapts to both modes.

## Failure Handling

- Missing root manifest, missing assets, path traversal, or ID conflict: import rejected without overwriting existing directories.
- CSS using non-allowlisted functions, external references, nested rules, or unsafe declarations: import rejected with the offending CSS file and rule reported.
- Background/font request, decode, or activation save failure: frontend keeps the current theme without destroying old assets prematurely; the user can re-select a built-in theme. Asset requests and decoding each have a 10-second timeout phase.
- Remote asset network failure on an active theme: that window keeps its current theme or built-in base while the Appearance page still shows the theme list and retry controls. Backend `active` ID is not overwritten by one window's network issue.
- Marketplace list or download failure: the Appearance page retains installed themes and the active theme while showing errors and retry controls; remote failures never become active state.
- When multi-window networks diverge, one window may temporarily keep an older theme. SSE reconnection and window focus trigger a re-read; instant consistency across disconnected windows is not guaranteed.
- Successful switching clears old decoration layers, observers, dynamic styles, `FontFace`, and Blob URLs; stale async requests cannot overwrite a newer selection.

## HTTP Automation

Use the current Tron instance's Profile protection and access configuration without guessing addresses or tokens. JSON responses return `code="0"` on success with business data in `data`. Error codes: `101025001` invalid content/CSS/version, `101025002` not found, `101025003` ID conflict, `101025004` storage failure, `101025005` package size exceeded, `101025006` built-in theme protected.

| Method | Path | Parameters / Body |
| --- | --- | --- |
| GET | `/api/v1/system/skins` | `data` is an array containing built-in `default` / `brand` / `matrix` |
| POST | `/api/v1/system/skins` | Raw file bytes (not multipart); returns `data.skin`; installs only without activating |
| GET | `/api/v1/system/skins/active` | `data.skin` |
| PUT | `/api/v1/system/skins/active` | JSON `{ "id": "my-theme" }`; returns `data.skin` |
| DELETE | `/api/v1/system/skins/{id}` | Uninstalls a custom theme; built-in or retired IDs return protected / not found |
| GET | `/api/v1/system/skins/{id}/resources/{path}` | Binary image/font/CSS with MIME type and `nosniff` |
| GET | `/api/v1/system/skins/events` | SSE `skin-changed` to trigger reload |
| GET | `/api/v1/system/skins/market?current=1&size=20` | Marketplace page; `data` contains `current` / `size` / `total` / `records` |
| POST | `/api/v1/system/skins/market/{id}/install` | Downloads and installs a marketplace theme; returns `data.skin`; does not auto-activate |

API activation verifies only that local resources exist—it does not prove clients can decode them or reach remote URLs. Use the Appearance page for real rendering verification.

## Manual Recovery

If the theme UI becomes unusable, stop the backend and change only `skins/active.json` to `{"id":"default"}`, then restart; do not delete other user configuration. Custom theme directories are not automatically cleaned up and can still be uninstalled from the UI after recovery.
