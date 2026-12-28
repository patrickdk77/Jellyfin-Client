# Rules for contributors and coding agents

Read [docs/architecture.md](docs/architecture.md) first. It says which crate does what.

## Settings

A setting belongs to the user's Jellyfin profile, unless it depends on the computer. The reasons and the split are in [Settings](docs/architecture.md#settings).

- If Jellyfin or Jellyfin Web has a field for it, use that field, its name and its unit.
- If not, put it in the app's own object in the profile, under the name it has in `settings.json`.
- Before you save, read the object from the server again. Change your own keys only and send the whole object back. Other apps keep their settings there too.
- `settings.json` holds a copy for when the server does not answer.
- If saving fails, tell the user and show what the server has.
- Never put tokens, passwords or plugin settings in the profile.
- Do not rename a key that is already in use, in `settings.json` or on the server.

Put every new setting in one of the lists `JELLYFIN_SETTINGS`, `APP_SETTINGS` and `LOCAL_SETTINGS` in `crates/core/src/store.rs`. A test checks it.

## Texts

Every text for the user goes through `t!`, `plural!` or `texts!`. [Translations](docs/translations.md#texts-in-the-code) says how. A test finds most of the texts that do not.

## Code

- `crates/` must not depend on gpui. Only `src` may.
- Playback never waits for a plugin.
- What may hold the screensaver off, what closes it and which titles it may show is in [Screensaver](docs/architecture.md#screensaver).
- `vendor/` has changed copies of other crates. List every change in [vendor/README.md](vendor/README.md).
- A test must never touch real user data. Set `JELLYFIN_CLIENT_DIR` to an empty folder.

## Before you send a change

```sh
cargo fmt --check -p jellyfin-client -p jfc-books -p jfc-core -p jfc-css -p jfc-plugins -p jfc-secret -p jfc-text
cargo test --workspace
cargo clippy --workspace --all-targets
```

- Clippy must not print a message that was not there before.
- Tests that need libmpv, ffmpeg, a graphics card or the network are marked `ignore`. Run the ones for the part you changed.
- One change per pull request, based on `dev`.
- Say in the pull request what you tested, on which system, and what you could not test.
