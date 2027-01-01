# Themes

Open Themes, select a theme in the list and choose one of its variants. Every page changes at once, also the ones that are already open. To go back to the look without a theme, choose **Kasafin**, the first one in the list.

Above the variants the app draws a small Home and a small page of a movie with that theme. Point at a variant, an add-on or a local theme to see there what a click would do. Your own colors and QuickCSS are in these small pages too.

An add-on needs its theme. If you choose one of a theme that is off, the first variant of that theme turns on with it. Another click takes only the add-on away.

To add your own, use **Local themes > Open folder**, add a CSS file and select Refresh. For small changes, paste rules into QuickCSS and select Apply. These rules also stay on with Kasafin. Its page tells you then and has a button that opens them.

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

Everything that only the app has takes its colors from the page, the text, the main button and the dialogs of the theme. If a text cannot be read on its ground, the app makes it lighter or darker. If a theme has light menus on a dark page, menus stay light, and dialogs get the colors of the page.

Some things are left out because they would take too much memory or time:

- Pictures with more than 40 million pixels, and SVG files that are larger than 1 MB or repeat more than 16 pieces with `<use>`
- Everything after the 32nd picture and the 64th font
- The gradients and pictures of a part with more than 16 layers or more than 64 colors in one gradient. It keeps its plain color.

The app keeps what it has downloaded for a theme. At its start it deletes files that are older than 30 days and belong to no theme that is on.

A theme cannot move parts to another place. Animations, `clip-path`, counters and drawings in `::before` or `::after` have no effect.

On a TV the root element has the class `layout-tv` instead of `layout-desktop`. A theme changes colors, grounds, fonts, corners, borders and shadows on every page there. Sizes, positions and the space between cards stay as they are.

What you select with the remote takes its colors from the rules for `:focus`, for example `.actionSheetMenuItem:focus` or `.detailButton.show-focus:focus`. The ring around a card takes the border or the shadow of `.card:focus`. If a theme has no such rule, the app takes the accent. It makes the color lighter or darker until it stands out from what is next to it by 3 to 1.

Under **Settings > Themes** the small Home and the small page of a movie are at the right side. They show the line that is selected before you press OK.
