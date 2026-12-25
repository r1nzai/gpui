# What this fork changes

This is [Zed's GPUI](https://github.com/zed-industries/gpui) with changes by [r1nzai](https://github.com/r1nzai), made for [Zen](https://github.com/r1nzai/Zen). It follows Zed's `main`: the last commit merged is [`cdd4e3f8`](https://github.com/zed-industries/gpui/commit/cdd4e3f8a47e338e8a0f0142f8072668e9612cc6), of 24 December 2026, and `git diff cdd4e3f8` shows each change. Every changed source file says so at its top. It is licensed under Apache-2.0, as GPUI is.

## Painting

- Backdrop blur and saturation, as CSS's `backdrop-filter`.
- `Window::set_backdrop_ground`: the color a window that isn't opaque lays under its backdrops, which see only what the window itself painted.
- Layers: opacity, scale, translate, perspective tilt and masks for a whole subtree, and `paint_effects` for custom ones.
- Radial gradients (`radial_gradient`), linear gradients with up to four stops (`linear_gradient_stops`) and dot grids (`dot_grid`), interpolated as CSS does.
- Backgrounds clipped to text or to the border (`background_clip`), text shadows, and drop shadows that follow a layer's shape.
- Shadows as CSS draws them: only outside the element, inset ones on the padding box, and blurred exactly, so a glow is as even at the corners as along the sides.
- Borders painted under an element's children.
- A line or an inset edge thinner than a device pixel, as at a zoom of 80%, is drawn one pixel thick, never dropped.
- `SvgRaster` and `Window::paint_svg_raster`: a large SVG that changes size is rasterized in the background, with its last raster stretched meanwhile, and keeps only one.
- View transitions: a still picture of the window with the new page drawn under it.

## Text

- Letter-spacing.
- Tooltips and drag previews are as wide as their text, not as its longest word.
- Line boxes, baselines and widths laid out in CSS's 1/64px units, and glyphs placed as Chrome places them.
- On Windows, glyph coverage corrected as Chrome's; COLRv1 emoji.
- Grapheme and word boundaries.

## Motion

- `.transition(duration, easing)`: an element eases into its hover, focus or pressed style, as a CSS transition does.
- `cubic_bezier` easing.

## Layout and input

- `zoomed()` and `Window::with_zoom`: a subtree laid out in its own units and drawn at another size, with its pointer events and text input to match.
- `Window::set_page_zoom`: everything in a window shown larger or smaller, as a browser's page zoom.
- Touch on Windows, including dragging and swipes that share a direction with scrolling.
- Roving focus groups for arrow keys.
- What the keyboard focuses is scrolled into view, as in a browser.
- Buttons and fields inside a `WindowControlArea::Drag` get their own clicks.
- Moving a window doesn't redraw it.
- On Windows, an app's own child window shows under GPUI's drawing, not over it: where the window draws nothing, unless it's opaque (the `child_window` example).
- State kept for hidden elements, `on_unhandled_key`, and `LocalTime`.

## Where it works

- **Windows (Direct3D 11):** everything above. This is where it's tested most.
- **Linux (wgpu):** everything above except what is marked as Windows only. It passes its tests, but has been used less than Windows.
- **Web (wgpu):** shares Linux's renderer. The changes haven't been tested there.
- **macOS and iOS (Metal):** backdrop blur and layers aren't drawn yet. Gradients, borders and shadows are written but haven't been run on a Mac.
