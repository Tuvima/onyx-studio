# Onyx Studio brand

The look of Onyx Studio is a dark stone with one warm ember: calm greys everywhere, and orange only where something needs attention or action.

## Logo

| File | Use |
| --- | --- |
| [`assets/brand/onyx-studio-mark.svg`](../assets/brand/onyx-studio-mark.svg) | The mark alone: app icon, tray icon, favicon, small spaces |
| [`assets/brand/onyx-studio-mark-512.png`](../assets/brand/onyx-studio-mark-512.png) | 512 px PNG of the mark, the source for installer and OS icons |
| [`assets/brand/onyx-studio-wordmark-on-dark.svg`](../assets/brand/onyx-studio-wordmark-on-dark.svg) | Mark + name, for dark backgrounds (light text) |
| [`assets/brand/onyx-studio-wordmark-on-light.svg`](../assets/brand/onyx-studio-wordmark-on-light.svg) | Mark + name, for light backgrounds (dark text) |
| [`assets/brand/onyx-studio-wordtype.svg`](../assets/brand/onyx-studio-wordtype.svg) | Name only, in `currentColor`, for the app's title bar and headers |

The name is set in **Tuvima Sans** (used only here), in capitals with 8% letter spacing, the same style as other Tuvima wordmarks: **ONYX** in Bold (700) and STUDIO in Regular (400). The letters are converted to outlines, so the files look the same without the font installed.

Don't recolour, stretch, rotate or add effects to the mark. Leave clear space around it of at least a quarter of its height.

## Colours

### Ember (accent)

Taken from the orange facet of the mark.

| Token | Hex | Use |
| --- | --- | --- |
| `ember-600` | `#ff4700` | Pressed state of primary buttons |
| `ember-500` | `#ff7900` | **The accent**: primary buttons, active tab, focus ring, progress bars, the running status dot, links on dark |
| `ember-400` | `#ff9500` | Hover state, highlights in charts |
| `ember-300` | `#ffbd10` | Tokens/sec and other live speed figures; warnings (with an icon, never colour alone) |
| `ember-text-light` | `#c2410c` | Orange text and links in the light theme (5.2:1 on white) |

### Stone (neutrals)

Taken from the grey facets of the mark.

| Token | Hex | Use |
| --- | --- | --- |
| `stone-950` | `#16181d` | App background (dark theme) |
| `stone-900` | `#1c1f26` | Sidebar, title bar |
| `stone-850` | `#282b32` | Cards, panels |
| `stone-800` | `#343740` | Raised surfaces, inputs |
| `stone-700` | `#454953` | Borders, dividers |
| `stone-600` | `#585c67` | Disabled controls |
| `stone-500` | `#696e7a` | Secondary icons |
| `stone-400` | `#777c89` | Secondary text |
| `stone-200` | `#c4c9d4` | Body text on dark |
| `stone-50` | `#f2f3f5` | Headings on dark; light-theme background |

## Using the accent

- **One accent per screen area.** Orange marks the one thing to do or watch: the main button, the current step, live progress. Everything else stays grey.
- **Primary buttons:** `ember-500` fill with `stone-950` text. White text on orange is too faint (2.6:1); dark text reads at 6.8:1.
- **Status:** grey = stopped, ember = loading or running. Errors use a separate red (`#ef4444`) so they are never confused with the accent.
- **Fit badges:** *Fits on GPU* in green (`#22c55e`), *Runs with RAM help* in `ember-300`, *Won't run* in red. Each badge also has an icon and a word, never colour alone.
- **Light theme:** keep the same layout; swap surfaces to `stone-50` and white, and use `ember-text-light` for orange text. Buttons keep the `ember-500` fill.

## Type

- **Inter** for all interface text, headings and numbers, the same typeface as other Tuvima products ([`assets/fonts/InterVariable-Latin.woff2`](../assets/fonts/InterVariable-Latin.woff2), SIL Open Font License 1.1). Bundled with the app, never loaded from the internet.
- **Tuvima Sans** only in the logo wordmark, which is already converted to outlines in the logo files. It is not used for interface text.
- 14 px base size; screen titles 28 px SemiBold (600); large figures such as tokens/sec 40 px Bold (700).
