# Vimmer logo set

## Meaning
Three play triangles, all pointing right: two smaller ones (template and material) flow into the large one (the finished video).

## Colors
| Role | HEX | RGB |
|---|---|---|
| Indigo (gradient start, lower left) | #6366E8 | 99, 102, 232 |
| Cyan (gradient end, upper right) | #65D0EB | 101, 208, 235 |
| Mid blue (light version, medium triangle) | #64A0EA | 100, 160, 234 |
| Deep indigo (wordmark, dark surfaces) | #1A1B4B | 26, 27, 75 |
| White (triangles) | #FFFFFF | 255, 255, 255 |

Triangle opacities on the gradient tile: small 55%, medium 80%, large 100%.

## Typeface
The wordmark is Inter Display Bold, converted to outlines (no font needed). Inter is licensed under the SIL Open Font License.

## Files
- `svg/logo-primary.svg` — master icon: gradient tile, white triangles, 512 grid.
- `svg/logo-light.svg` — white tile with colored triangles, for light pages and print.
- `svg/logo-mono-*.svg` — one-ink versions (indigo, black, white), triangles knocked out.
- `svg/mark-*.svg` — the three triangles without the tile.
- `svg/logo-tight.svg` — no padding, for favicons and tiny sizes.
- `svg/logo-circle.svg` — round avatar.
- `svg/lockup-horizontal-*.svg`, `svg/lockup-vertical-*.svg` — icon with wordmark. `color` = dark text for light backgrounds, `white` = white text for dark backgrounds, `light` = light icon with dark text.
- `svg/wordmark-*.svg` — wordmark alone.
- `svg/app-icon*.svg` — full-bleed, maskable and macOS-grid sources.
- `png/` — raster exports and `social-preview-1200x630.png`.
- `app-icons/` — `icon.icns` (macOS), `icon.ico` (Windows, 16-256), `macos-*.png`, `ios-appstore-1024.png`.
- `favicon/` — favicon.ico, favicon.svg, apple-touch-icon, android-chrome, maskable, site.webmanifest, head-snippet.html.

## Usage
- Clear space: at least 1/4 of the tile width on every side.
- Minimum size: 16 px on screen, 6 mm in print.
- The gradient always runs from indigo at lower left to cyan at upper right.
- For one-color printing use `logo-mono-*`; do not print the gradient in a single ink.
- Do not rotate the mark: the triangles must point right.
