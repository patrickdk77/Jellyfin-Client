# Vendored crates

`gpui` and `gpui_renderer_d3d11` 0.3.0 from crates.io, Apache-2.0, examples removed.

Modified for this project: `backdrop_filter` style, with a blur and color matrix pass in the D3D11 renderer.
The first commit in this folder is the stock code, so `git log -p vendor` shows every change.

Windows only. The wgpu renderer ignores the style.
