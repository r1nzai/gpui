# What this fork changes

This is [Zed's GPUI](https://github.com/zed-industries/gpui) 0.3.0 with changes by [r1nzai](https://github.com/r1nzai), made for [Zen](https://github.com/r1nzai/Zen). Every changed source file says so at its top; `git diff v0.3.0` shows each change. It is licensed under Apache-2.0, as GPUI is.

## Painting

- Backdrop blur and saturation, as CSS's `backdrop-filter`.
- Layers: opacity, scale, translate, perspective tilt and masks for a whole subtree, and `paint_effects` for custom ones.
- Radial gradients (`radial_gradient`), linear gradients with up to four stops (`linear_gradient_stops`) and dot grids (`dot_grid`), interpolated as CSS does.
- Backgrounds clipped to text or to the border (`background_clip`), text shadows, and drop shadows that follow a layer's shape.
- Shadows as CSS draws them: only outside the element, inset ones on the padding box.
- Borders painted under an element's children.
- View transitions: a still picture of the window with the new page drawn under it.

## Text

- Letter-spacing.
- Line boxes, baselines and widths laid out in CSS's 1/64px units, and glyphs placed as Chrome places them.
- On Windows, glyph coverage corrected as Chrome's; COLRv1 emoji.
- Grapheme and word boundaries.

## Motion

- `.transition(duration, easing)`: an element eases into its hover, focus or pressed style, as a CSS transition does.
- `cubic_bezier` easing.

## Layout and input

- `zoomed()` and `Window::with_zoom`: a subtree laid out in its own units and drawn at another size, with its pointer events and text input to match.
- Touch on Windows, including dragging and swipes that share a direction with scrolling.
- Tab moves focus by default; roving focus groups for arrow keys.
- State kept for hidden elements, `on_unhandled_key`, and `LocalTime`.

## Where it works

- **Windows (Direct3D 11):** everything above. This is where it's tested most.
- **Linux (wgpu):** everything above except what is marked as Windows only. It passes its tests, but has been used less than Windows.
- **Web (wgpu):** shares Linux's renderer. The changes haven't been tested there.
- **macOS and iOS (Metal):** backdrop blur and layers aren't drawn yet. Gradients, borders and shadows are written but haven't been run on a Mac.
