# Vendored crates

`gpui`, `gpui_renderer_d3d11` and `gpui_renderer_wgpu` 0.3.0 from crates.io, Apache-2.0, examples removed.

Modified for this project:

- `backdrop_filter` style, with a blur and color matrix pass in the D3D11 renderer. The wgpu renderer ignores it.
- 10-bit video output in the wgpu renderer.
- `surface` on Linux, which draws an RGBA image from a DMA-BUF. The wgpu renderer imports the buffer through Vulkan. `gpu_specs` returns the render node and the format modifiers to allocate it with.

`git log -p vendor` shows the changes. `gpui` and `gpui_renderer_d3d11` start from the stock code.
