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

The app asks the style sheet about every part that Jellyfin Web has too, such as the header, the tabs, cards, buttons, fields, menus and dialogs. It knows the page, the ids and the attributes around a part, so `#indexPage .itemsContainer > .card` matches the cards of Home and no others. A theme can set:

- Colors, borders, corners, shadows and opacity
- Fonts, weight, italics, upper case and the place of a text
- Grounds with any number of linear and radial gradients and pictures
- The margin of cards, which replaces the space between them
- What a part looks like with the pointer on it
- `display: none` for some parts, for example the logo or the second line of a card
- `backdrop-filter`, on Windows only and not over playing video

Everything that only the app has takes its colors from the page, the text, the main button and the dialogs of the theme. If a text cannot be read on its ground, the app makes it lighter or darker.

A theme cannot move parts to another place. Animations, `clip-path`, counters and drawings in `::before` or `::after` have no effect.

On a TV the root element has the class `layout-tv` instead of `layout-desktop`. On Home and in the libraries of a TV, a theme changes colors, fonts, corners, borders and shadows. Sizes and positions stay as they are.
