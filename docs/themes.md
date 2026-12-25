# Themes

Open Themes and choose a variant to turn it on. Choose it again to turn it off.

To add your own, use **Local themes > Open folder**, add a CSS file and select Refresh. For small changes, paste rules into QuickCSS and select Apply.

```css
.backgroundContainer { background-color: #181926; }
.skinHeader { background-color: #24273acc; backdrop-filter: blur(14px); }
.sectionTitle { color: #8aadf4; }
.cardText { color: #cad3f5; }
.videoOsdBottom { background-color: #181926dc; }
```

**Themes > Appearance** sets the interface scale and overrides the background, header, accent and text colors. Overrides are saved per variant and win over the theme's CSS. Ctrl with + or - changes the scale and Ctrl+0 resets it.

## Supported CSS

The client maps Jellyfin Web class names to native controls. It supports:

- Colors, borders, shadows and two-stop linear gradients
- Text alignment, spacing, dimensions and common flex layouts
- Card hover and active states
- `backdrop-filter`, on Windows only and not over playing video

Masks, image URLs, animations and selectors that need the full browser page have little or no effect.

On a TV the root element has the class `layout-tv` instead of `layout-desktop`. On Home and in the libraries of a TV, a theme changes colors, fonts, corners, borders and shadows. Sizes and positions stay as they are.
