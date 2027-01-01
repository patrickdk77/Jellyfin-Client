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

Pictures and fonts can be in the same folder as the CSS file or in a folder inside of it. Write their address relative to the file:

```css
.backgroundContainer { background: url(wall.jpg) center / cover; }
@font-face { font-family: Own; src: url(fonts/own.woff2); }
```

In QuickCSS the same picture is `url(themes/wall.jpg)`. The app does not read files outside of the folder of the themes, not even through a link in it. `@import` takes https addresses only. After you replace a picture in an inner folder, select Refresh. Give a font that you replace another name.

Under **Themes > Appearance**, **Auto** scales the interface to fit the window. Turn it off to restore your last manual scale. Ctrl with + or - switches to manual scaling from the current size. Ctrl+0 sets it to 100%. Each device keeps its own scale.

You can also override the background, header, accent and text colors. Overrides are saved per variant and win over the theme's CSS.

## Supported CSS

The client maps Jellyfin Web class names to native controls. It supports:

- Colors, borders, shadows and two-stop linear gradients
- Text alignment, spacing, dimensions and common flex layouts
- Card hover and active states
- `backdrop-filter`, on Windows only and not over playing video

Masks, image URLs, animations and selectors that need the full browser page have little or no effect.

On a TV the root element has the class `layout-tv` instead of `layout-desktop`. On Home and in the libraries of a TV, a theme changes colors, fonts, corners, borders and shadows. Sizes and positions stay as they are.
