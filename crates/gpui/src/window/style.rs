// Modified from Zed's GPUI by r1nzai: see CHANGES.md.
use crate::{
    App, BackdropStyle, BackgroundClip, Bounds, Corners, Edges, Fill, Hsla, LayerEffects,
    LayerStyle, Pixels, Style, Window, color::BackgroundTag, point, quad, size, transparent_black,
};

/// Use this struct for interfacing with the 'debug_below' styling from your own elements.
/// If a parent element has this style set on it, then this struct will be set as a global in
/// GPUI.
#[cfg(debug_assertions)]
pub struct DebugBelow;

#[cfg(debug_assertions)]
impl crate::Global for DebugBelow {}

impl Style {
    /// Paints the background of an element styled with this style.
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        continuation: impl FnOnce(&mut Window, &mut App),
    ) {
        // As in browsers, group effects that change nothing draw no layer.
        let Some(layer) = self
            .layer
            .as_ref()
            .filter(|layer| **layer != LayerStyle::default())
        else {
            self.paint_box(bounds, false, window, cx, continuation);
            return;
        };
        let origin = bounds.origin
            + point(
                bounds.size.width * layer.origin.x,
                bounds.size.height * layer.origin.y,
            );
        let effects = LayerEffects {
            tilt: None,
            opacity: layer.opacity,
            scale: size(layer.scale.x, layer.scale.y),
            origin,
            translate: layer.translate,
            mask_gradient: layer.mask.map(|mask| (mask, bounds)),
            shadow: None,
            backdrop: self.backdrop(bounds, window),
        };
        window.paint_effects(effects, |window| {
            self.paint_box(bounds, true, window, cx, continuation)
        });
    }

    /// What `backdrop_blur` blurs behind an element with these bounds.
    fn backdrop(&self, bounds: Bounds<Pixels>, window: &Window) -> Option<BackdropStyle> {
        Some(BackdropStyle {
            bounds,
            corner_radii: self
                .corner_radii
                .to_pixels(window.rem_size())
                .clamp_radii_for_quad_size(bounds.size),
            blur: self.backdrop_blur?,
            saturation: self.backdrop_saturation.unwrap_or(1.),
        })
    }

    fn paint_box(
        &self,
        bounds: Bounds<Pixels>,
        backdrop_painted: bool,
        window: &mut Window,
        cx: &mut App,
        continuation: impl FnOnce(&mut Window, &mut App),
    ) {
        #[cfg(debug_assertions)]
        if self.debug_below {
            cx.set_global(DebugBelow)
        }

        #[cfg(debug_assertions)]
        if self.debug || cx.has_global::<DebugBelow>() {
            window.paint_quad(crate::outline(
                bounds,
                crate::red(),
                crate::BorderStyle::default(),
            ));
        }

        let rem_size = window.rem_size();
        let corner_radii = self
            .corner_radii
            .to_pixels(rem_size)
            .clamp_radii_for_quad_size(bounds.size);

        let border_widths = self.border_widths.to_pixels(rem_size);

        window.paint_drop_shadows(bounds, corner_radii, &self.box_shadow);

        if !backdrop_painted && let Some(backdrop) = self.backdrop(bounds, window) {
            window.paint_backdrop(
                backdrop.bounds,
                backdrop.corner_radii,
                backdrop.blur,
                backdrop.saturation,
            );
        }

        let background_color = self.background.as_ref().and_then(Fill::color);
        if background_color.is_some_and(|color| !color.is_transparent()) {
            let mut border_color = match background_color {
                Some(color) => match color.tag {
                    BackgroundTag::Solid
                    | BackgroundTag::PatternSlash
                    | BackgroundTag::Checkerboard
                    | BackgroundTag::DotGrid => color.solid,

                    BackgroundTag::LinearGradient | BackgroundTag::RadialGradient => color
                        .colors
                        .first()
                        .map(|stop| stop.color)
                        .unwrap_or_default(),
                },
                None => Hsla::default(),
            };
            border_color.a = 0.;
            // Invisible borders place a gradient or pattern on the padding box, as in CSS.
            let background_borders = match background_color {
                Some(color) if color.tag != BackgroundTag::Solid => border_widths,
                _ => Edges::default(),
            };
            match self.background_clip {
                BackgroundClip::BorderBox => window.paint_quad(quad(
                    bounds,
                    corner_radii,
                    background_color.unwrap_or_default(),
                    background_borders,
                    border_color,
                    self.border_style,
                )),
                // The border is painted with it, under it.
                BackgroundClip::BorderArea => window.paint_quad(
                    quad(
                        bounds,
                        corner_radii,
                        background_color.unwrap_or_default(),
                        border_widths,
                        self.border_color.unwrap_or(border_color),
                        self.border_style,
                    )
                    .background_clip(BackgroundClip::BorderArea),
                ),
                // Painted with the children, below.
                BackgroundClip::Text => {}
            }
        }
        let background_in_border = self.background_clip == BackgroundClip::BorderArea
            && background_color.is_some_and(|color| !color.is_transparent());

        // As in CSS, inset shadows fall inside the border, on the padding box.
        let scale_factor = window.scale_factor();
        let drawn = (window.snap_border_widths(border_widths)).map(|w| Pixels(w.0 / scale_factor));
        let padding_box = Bounds::from_corners(
            bounds.origin + point(drawn.left, drawn.top),
            bounds.bottom_right() - point(drawn.right, drawn.bottom),
        );
        let inner_radius =
            |radius: Pixels, a: Pixels, b: Pixels| (radius - a.max(b)).max(Pixels::ZERO);
        let padding_radii = Corners {
            top_left: inner_radius(corner_radii.top_left, border_widths.top, border_widths.left),
            top_right: inner_radius(
                corner_radii.top_right,
                border_widths.top,
                border_widths.right,
            ),
            bottom_right: inner_radius(
                corner_radii.bottom_right,
                border_widths.bottom,
                border_widths.right,
            ),
            bottom_left: inner_radius(
                corner_radii.bottom_left,
                border_widths.bottom,
                border_widths.left,
            ),
        };
        window.paint_inset_shadows(padding_box, padding_radii, &self.box_shadow);

        // As in CSS, the border goes over the background and inset shadows, under the content.
        if self.is_border_visible() && !background_in_border {
            let mut background = self.border_color.unwrap_or_default();
            background.a = 0.;
            window.paint_quad(quad(
                bounds,
                corner_radii,
                background,
                border_widths,
                self.border_color.unwrap_or_default(),
                self.border_style,
            ));
        }

        match background_color {
            Some(background)
                if self.background_clip == BackgroundClip::Text && !background.is_transparent() =>
            {
                // The children are the mask: only their alpha shows, of the background.
                window.paint_masked_effects(
                    LayerEffects::default(),
                    |window| {
                        window.paint_quad(quad(
                            bounds,
                            corner_radii,
                            background,
                            border_widths,
                            transparent_black(),
                            self.border_style,
                        ))
                    },
                    |window| window.paint_text_clip(|window| continuation(window, cx)),
                );
            }
            // A browser draws text on blurred glass in a layer of its own.
            _ if self.backdrop_blur.is_some() => {
                window.with_grayscale_text(|window| continuation(window, cx))
            }
            _ => continuation(window, cx),
        }

        #[cfg(debug_assertions)]
        if self.debug_below {
            cx.remove_global::<DebugBelow>();
        }
    }

    fn is_border_visible(&self) -> bool {
        self.border_color
            .is_some_and(|color| !color.is_transparent())
            && self.border_widths.any(|length| !length.is_zero())
    }
}
