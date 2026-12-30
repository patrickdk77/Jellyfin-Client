# Vendored crates

`gpui`, `gpui_platform_linux`, `gpui_renderer_d3d11` and `gpui_renderer_wgpu` 0.3.0 from crates.io, Apache-2.0, examples removed.

`gpui-mobile` from [itsbalamurali/gpui-mobile](https://github.com/itsbalamurali/gpui-mobile) at `a6d4262a4d2b5cb75faf609b9e325e4df08f78c4`, used under Apache-2.0, screenshots removed. The activity in `android/src/main/java/dev/gpui/mobile` comes from the same commit.

Modified for this project:

- On Windows, DirectComposition draws the controls above the mpv child window so window capture includes both.
- `backdrop_filter` style, with a blur and color matrix pass in the D3D11 renderer. The wgpu renderer ignores it.
- `has_system_feature` in `gpui-mobile`, which asks Android's package manager.
- `set_logical_width` in `gpui-mobile`, which gives the window the same width in logical pixels in every mode of a TV.
- 10-bit video output in the wgpu renderer.
- On Wayland, a window with a transparent background draws with 8 bits per color, see `update_background` in the wgpu renderer. A format with 10 bits per color has only four steps of opacity.
- `Window::is_blank`, which tells whether the last frame shows nothing at all.
- In the wgpu renderer, OpenGL ES outside of a browser: RGBA pictures, and drawing data in a texture if the driver wants blocks of 16 bytes. On Android it asks for Vulkan or OpenGL ES, never for both.
- In the wgpu renderer, every weight that a variable font names, from [zed-industries/gpui#313](https://github.com/zed-industries/gpui/pull/313). Before, bold text in such a font was not bold. The same for the italics of a font that has them in the same file, like Roboto from Android 12 on.
- `surface` on Linux, which draws an RGBA image from a DMA-BUF. The wgpu renderer imports the buffer through Vulkan. `gpu_specs` returns the render node and the format modifiers to allocate it with.
- On X11 a held key sends no releases before its repeats, only one when it is let go.
- `Window::monitors` and `Window::set_fullscreen_monitor`, on X11 and Wayland.
- Menus keep away from `safe_area`, so that no line of one is behind the buttons of the system. The change is in `anchored.rs` of `gpui`.
- `Window::stop_touch_momentum` in `gpui`, for a sheet that a finger throws down. The scroll went on without anything to move, and the next tap only stopped it.
- `Window::click_targets`, which lists what can be clicked and how to scroll to it, for remotes and gamepads.
- `set_keyboard_input` in `gpui-mobile` works on Android, too. The activity asks for a keyboard without suggestions for a password, and the return key of a field with an action arrives as the key `enter`. A new setting also reaches a keyboard that is open already. The app builds its own copy of the activity, `android/src/main/java/dev/gpui/mobile/GpuiInputActivity.java`. A change belongs into both files.
- In `gpui-mobile`, a window is visible from onStart to onStop of the activity, and draws as long as it is. Before, it was hidden as soon as it lost the focus, and `set_hidden_without_focus` keeps it that way for a TV. This is for `run_event_loop`. With the loop in `host.rs` a window is always visible.
- In `gpui-mobile`, the space bar is the key `space` as on every other system, and still types a space. `is_held` says that a key only comes again because it is down.
- `insets_changed` in `gpui-mobile`, for the activity to call when a bar of the system or the keyboard comes or goes. The height of the keyboard is in `ime` and not in `safe_area`. `getInsets` tells them apart from Android 11 on, before that the stable insets do.
- The activity of `gpui-mobile` drops an event of AccessKit that comes after the last screen reader has left. Android throws for it, and AccessKit ended the app because of that.
- `open_url` in `gpui-mobile` opens links on Android, with its own package `url_launcher`. `can_launch_url` does not count the stub that Google TV has in place of a browser.
- In `gpui-mobile`, names for gamepad, media and color keys, triggers as keys, and volume keys left to Android. `set_high_frame_rate` lets a video on another layer decide about the refresh rate. Android gets grayscale text, because subpixel text has no opacity of its own.

`git log -p vendor` shows the changes. `gpui` and `gpui_renderer_d3d11` start from the stock code.
