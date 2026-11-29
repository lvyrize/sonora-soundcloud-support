# Third-party crates, patched

## gpui_linux

GPUI's Linux platform crate, copied from
[sonorahq/gpui@494c588](https://github.com/sonorahq/gpui/tree/494c588e2950ebf1ca952ef03abbc07e7f0bb3c0/crates/gpui_linux)
and patched in through `[patch]` in the workspace `Cargo.toml`. Its manifest has the GPUI
workspace's inherited dependencies written out, so it builds on its own.

The one change, in `src/linux/wayland/client.rs`: when the last window closes, the shared GPU
context (wgpu instance, device, pipelines, and with them the Vulkan driver and its shader
compiler) is dropped and the heap trimmed. LLVM, which Mesa's Vulkan driver links, stays mapped (about
20 MB) since it never unloads. GPUI otherwise keeps it for the rest of the run, so
Sonora sitting in the tray held on to about 100 MB after any window — the main one or the
desktop lyrics layer — had been open once. The next window sets the context up again.

## gpui_wgpu

GPUI's wgpu renderer, copied and patched in the same way. The one change, in
`src/wgpu_context.rs`: the wgpu instance starts Vulkan alone when Vulkan has an adapter, and
OpenGL as well only when it doesn't. GPUI started both, and starting OpenGL loads Mesa's GL
driver and LLVM (about 40 MB), which stay loaded for the rest of the run even though every
window draws with Vulkan.

When GPUI is bumped, copy both crates again from the new rev and carry the changes over, or
drop the patches if upstream has them.
