# Built-in agent avatars

Generated with the built-in `image_gen` tool on 2026-10-10. These WebP images are bundled local assets; no external image service is needed to display them. `avatarId` stores the filename stem. Legacy agents default to `robot`.

Bundled portraits are limited to 1024×1024 pixels to support the large picker preview on high-density displays. The original 1254×1254 PNGs were resized with Lanczos and encoded as WebP at quality 90 (method 6). Optimize future portraits before committing them; keep high-resolution originals outside Git.

| ID | Subject |
| --- | --- |
| robot | Friendly teal robot with antenna |
| fox | Orange fox explorer |
| cat | Cream cat with round glasses |
| owl | Purple owl scholar |
| astronaut | Blue astronaut helmet |
| wizard | Violet wizard with star hat |
| panda | Panda with green scarf |
| frog | Green frog with tiny crown |
| penguin | Penguin with orange scarf |
| raccoon | Grey raccoon engineer with goggles |
| rabbit | White rabbit with pink ears |
| dragon | Small turquoise dragon |
| sun | Friendly golden Sun with pixel rays |
| moon | Serene crescent Moon with craters |
| earth | Friendly blue-green Earth globe |
| mars | Rust-red Mars with craters |
| mercury | Grey rocky Mercury with craters |
| jupiter | Cream-and-rust Jupiter with Great Red Spot |
| pig | Pink pig farmer |
| dog | Golden-brown dog with red bandana |
| cow | Black-and-white cow with bell |
| sheep | Fluffy sheep with teal neckerchief |
| horse | Chestnut horse with blue scarf |
| snake | Emerald snake with tiny crown |
| rat | Grey mouse with yellow scarf |
| chinese-dragon | Vermilion Chinese dragon with golden whiskers |
| kucha | Grey-and-white fluffy dog with blue star harness |
| black-hole | Black hole with glowing pixel-art accretion ring |
| neo | Neo with black sunglasses against green digital code rain |
| red-blue-pills | Red and blue capsules against green digital code rain |
| tibo | Smiling man with short dark hair and a dark shirt |

## System Agent avatars

The shared picker also includes `codex`, `deepseek`, `opencode`, and `antigravity`,
backed by `public/agent-brands/{id}-pixel.png`. These IDs are accepted by the
backend and can be saved as custom avatars. System Agent cards and the picker
share the same asset mapping; `dsh` defaults to the `deepseek` avatar, and
`agy` defaults to the `antigravity` avatar.

## Prompt set

DeepSeek Harness uses a bundled custom blue whale avatar at
`public/agent-brands/deepseek-pixel.png`, selected by the system Agent code `dsh`.
It is generated with the built-in `image_gen` tool on 2026-11-02 and follows the
pixel-art style below. It is a custom avatar, not an official logo. The complete
generation prompt is recorded in `../systemAvatarGeneration.json`.

Antigravity (`agy`) uses a bundled custom pixel-art chevron avatar at
`public/agent-brands/antigravity-pixel.png`, selected by the system Agent code
`agy`. It is a custom pixel-art interpretation (not an official logo) created on
2026-12-29, keyed to a transparent background and padded onto a 1024×1024 PNG
canvas (~72% fill for circular crop safety). The generation prompt and brand
reference are recorded in `../systemAvatarGeneration.json`.

For cat, owl, astronaut, wizard, panda, frog, penguin, raccoon, rabbit and dragon, replace `{subject}` with the corresponding subject above:

```text
Use case: stylized-concept. Asset type: built-in avatar for Tron agent settings. Generate one square portrait of a {subject}. Retro 16-bit pixel art, big crisp square pixels, limited pastel palette, dark pixel outline, charming confident face, centered head and shoulders, fills 75 percent of square with safe margin, solid very pale warm-grey backdrop. Front-facing, readable at 48px. No text, no letters, no logo, no border, no UI, no gradient, no photorealism. Deliver a single avatar.
```

Robot:

```text
Use case: stylized-concept. Create one square built-in profile avatar: a friendly teal robot, centered head and shoulders, small antenna, warm confident expression. Retro 16-bit pixel art with large crisp square pixels, dark outlines, limited pastel colors. Solid pale warm grey background. Safe margins, readable at 48px. No text, no letters, no UI, no border, no watermark.
```

Fox:

```text
Use case: stylized-concept. Asset type: built-in avatar for Tron agent settings. Generate one square portrait of a orange fox explorer. Cohesive retro 16-bit pixel art, big crisp square pixels on an approximately 32x32 logical grid, limited pastel palette, dark pixel outline, charming confident face, centered head and shoulders, fills 75 percent of square with safe margin, solid very pale warm-grey backdrop. Front-facing, readable at 48px. No text, no letters, no logo, no border, no UI, no gradient, no photorealism. Deliver a single avatar.
```
