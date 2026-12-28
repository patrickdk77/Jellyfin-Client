# Client plugins

Open Plugins and choose New plugin to create a TypeScript template. For an existing plugin, use Open folder and copy its folder there. Rescan after editing. Rescan restarts enabled plugins. Review the permissions and enable the plugin. A change to its permission list requires enabling it again.

The folder name must match the manifest ID. Set `main` to `index.js` to use JavaScript. See the [type declarations](../crates/plugins/api/jellyfin.d.ts) and [bundled examples](../plugins). The app installs missing examples at startup and preserves local edits.

For example, create `plugins/rewind/manifest.json` with this content.

```json
{
    "id": "rewind",
    "name": "Rewind",
    "version": "1.0.0",
    "permissions": ["ui", "player"]
}
```

In the same folder, add `index.ts`.

```ts
jf.ui.insert(".videoOsdBottom", "append", h("button", {
    onClick() {
        jf.player.seekBy(-30000)
    }
}, "Back 30s"))
```

## Desktop support

- Use `#homeTab`, `.detailPageContent` and `.videoOsdBottom` for inserts. Each is a fixed slot. Text, nested rows, button clicks and item links work. Home sections render item links or a tree. Item links use `item/<id>`.
- Register a page with `jf.ui.page` and a matching `jf.ui.navItem` to link it from Plugins and from the menu of the account. Item and player menu actions accept type lists and async visibility checks. The desktop accepts dialogs, toast messages, key bindings, plugin CSS and Discord activity. Notifications appear inside the app. Use modifier order `ctrl+alt+shift+meta+fn`, omitting unused keys.
- Player commands, queue reads, playback events and native skip segments use the player bridge. JavaScript runs separately from playback. The bridge can drop events and commands under load.
- Jellyfin API calls use the signed-in account. Grant `library:write` only to code you trust. External requests require a matching `net:` permission. Redirects return to the plugin without being followed. The text of an error can be in the language of the user, so do not compare it.
- Settings and storage live in each plugin's `data.json`. Windows protects secret settings with DPAPI. Other settings and plugin storage are plain text. Edit text fields directly. Paste one line per list entry.

The declarations also cover features the desktop does not render yet, including overlays, arbitrary selector operations, images in plugin trees and data filters.

## Bundled features

These are independent client implementations of features listed in [awesome-jellyfin](https://github.com/awesome-jellyfin/awesome-jellyfin).

| Plugin | Scope |
| --- | --- |
| Sleep timer | Start or cancel a timer in the player. It pauses playback when it expires. |
| Intro skipper | Skip episode chapters named Intro, Opening or OP when a following chapter marks the end. No fingerprint generation. |
| Episode list | Choose an episode from the current season during playback. |
| Playback preferences | Apply playback speed and subtitle scale. |
| Media bar | Rotate through random movies and shows on Home. |
| Home sections | Add Favorites and Collections to Home. |
| Discord presence | Set your Discord application ID to share the current title and pause state. Not on Android, where no app can reach Discord. |
| ListenBrainz | Paste a ListenBrainz user token to submit music listens. |

Server authentication, library scanning, metadata providers and transcoders still require server support.
