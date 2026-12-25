// Added to Zed's GPUI by r1nzai: see CHANGES.md.
use crate::{
    App, AppContext as _, AtlasEntry, AtlasKey, Bounds, Context, DevicePixels, Entity, Hsla,
    Pixels, PlatformAtlas, RenderSvgParams, SharedString, Size, SvgAlphaMask, Task,
    TransformationMatrix, Window, svg_renderer::SvgContent,
};
use anyhow::Result;
use gpui_util::ResultExt;
use std::rc::Rc;

/// An SVG asset painted in one place, by [`Window::paint_svg_raster`]: for one that is large and
/// changes size, such as a page's background, as it takes longer than a frame to rasterize.
///
/// At a new size it's rasterized in the background, and what it was rasterized to before is painted
/// stretched until that's done. Only the last raster is kept. Keep it as the element's state
/// ([`Window::use_state`]), one for each place the SVG is painted.
pub struct SvgRaster {
    path: SharedString,
    atlas_path: SharedString,
    atlas: Rc<dyn PlatformAtlas>,
    shown: Option<Size<DevicePixels>>,
    ready: Option<(Size<DevicePixels>, SvgAlphaMask)>,
    rasterizing: Option<Task<()>>,
}

impl SvgRaster {
    /// The SVG asset at `path`. Nothing is loaded until it's painted.
    pub fn new(path: impl Into<SharedString>, window: &Window, cx: &mut Context<Self>) -> Self {
        Self {
            path: path.into(),
            atlas_path: format!("__svg_raster__{}", cx.entity_id()).into(),
            atlas: window.sprite_atlas.clone(),
            shown: None,
            ready: None,
            rasterizing: None,
        }
    }

    fn key(&self, size: Size<DevicePixels>) -> RenderSvgParams {
        RenderSvgParams {
            path: self.atlas_path.clone(),
            size,
        }
    }

    fn entry(
        &mut self,
        wanted: Size<DevicePixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<AtlasEntry>> {
        // Swapped here and not as it arrives: the frame on screen still draws the one before.
        if let Some((size, mask)) = self.ready.take()
            && self.shown != Some(size)
        {
            let mut mask = Some(mask);
            self.atlas
                .get_or_insert_svg_with(self.key(size), &mut || Ok(mask.take()))?;
            if let Some(before) = self.shown.replace(size) {
                self.atlas.remove(&AtlasKey::Svg(self.key(before)));
            }
        }
        let size = *self.shown.get_or_insert(wanted);
        if size != wanted && self.rasterizing.is_none() {
            self.rasterize(wanted, window, cx);
        }
        // Built here the first time, and when the graphics device was lost with all it held.
        let max_dimension = self.atlas.max_texture_dimension();
        self.atlas.get_or_insert_svg_with(self.key(size), &mut || {
            cx.svg_renderer
                .with_svg(&self.path, SvgContent::Embedded, |svg| {
                    svg.render_alpha_mask(size, max_dimension)
                })
        })
    }

    fn rasterize(&mut self, size: Size<DevicePixels>, window: &Window, cx: &mut Context<Self>) {
        let renderer = cx.svg_renderer.clone();
        let path = self.path.clone();
        let max_dimension = self.atlas.max_texture_dimension();
        let mask = cx.background_spawn(async move {
            renderer.with_svg(&path, SvgContent::Embedded, |svg| {
                svg.render_alpha_mask(size, max_dimension)
            })
        });
        let this = cx.weak_entity();
        self.rasterizing = Some(window.spawn(cx, async move |cx| {
            let mask = mask.await.log_err().flatten();
            this.update_in(cx, |this, window, _| {
                this.rasterizing = None;
                if let Some(mask) = mask {
                    this.ready = Some((size, mask));
                    window.refresh();
                }
            })
            .ok();
        }));
    }
}

impl Drop for SvgRaster {
    fn drop(&mut self) {
        if let Some(size) = self.shown {
            self.atlas.remove(&AtlasKey::Svg(self.key(size)));
        }
    }
}

impl Window {
    /// Paint an SVG that keeps its own raster, in one color, as [`Self::paint_svg`] does. Within a
    /// frame, paint a raster at one size only.
    pub fn paint_svg_raster(
        &mut self,
        raster: &Entity<SvgRaster>,
        bounds: Bounds<Pixels>,
        color: Hsla,
        cx: &mut App,
    ) -> Result<()> {
        self.invalidator.debug_assert_paint();
        let bounds = self.snap_bounds(bounds);
        let wanted = bounds.size.map(DevicePixels::from);
        if wanted.width.0 <= 0 || wanted.height.0 <= 0 {
            return Ok(());
        }
        let Some(entry) = raster.update(cx, |raster, cx| raster.entry(wanted, self, cx))? else {
            return Ok(());
        };
        let intrinsic = match entry.svg_size {
            Some(size) => size,
            None => entry.tile.bounds.size.map(|v| v.0 as f32),
        };
        self.insert_svg_sprite(
            bounds,
            entry.tile,
            intrinsic,
            TransformationMatrix::unit(),
            None,
            color,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AssetSource, IntoElement, Render, ScaledPixels, Styled as _, TestAppContext, canvas, point,
        px, size,
    };
    use std::{borrow::Cow, sync::Arc};

    struct Lines;

    impl AssetSource for Lines {
        fn load(&self, _: &str) -> Result<Option<Cow<'static, [u8]>>> {
            Ok(Some(Cow::Borrowed(
                br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 10"><path stroke="#fff" d="M0 5H16"/></svg>"##,
            )))
        }

        fn list(&self, _: &str) -> Result<Vec<SharedString>> {
            Ok(Vec::new())
        }
    }

    struct Page {
        width: f32,
        raster: Option<Entity<SvgRaster>>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (raster, width) = (self.raster.clone(), self.width);
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let Some(raster) = raster else { return };
                    let bounds =
                        Bounds::new(point(px(0.), px(0.)), size(px(width), px(width * 0.625)));
                    for _ in 0..2 {
                        window
                            .paint_svg_raster(&raster, bounds, crate::white(), cx)
                            .unwrap();
                    }
                },
            )
            .size_full()
        }
    }

    #[gpui::test]
    fn a_new_size_is_rasterized_behind_the_last(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.svg_renderer = crate::SvgRenderer::new(Arc::new(Lines), cx.text_system().clone());
        });
        let (page, ref mut cx) = cx.add_window_view(|window, cx| Page {
            width: 160.,
            raster: Some(cx.new(|cx| SvgRaster::new("lines.svg", window, cx))),
        });
        let raster = page.read_with(cx, |page, _| page.raster.clone().unwrap());
        // How wide it's painted, and how wide the raster is that's painted there.
        let widths = |cx: &mut crate::VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let sprites = &window.rendered_frame.scene.monochrome_sprites;
                assert_eq!(sprites.len(), 2);
                assert_eq!(sprites[0].tile, sprites[1].tile);
                let ScaledPixels(width) = sprites[0].bounds.size.width;
                let scale = window.scale_factor();
                (
                    width / scale,
                    sprites[0].tile.bounds.size.width.0 as f32 / scale,
                )
            })
        };
        let kept = |cx: &mut crate::VisualTestContext, width: f32| {
            cx.update(|window, cx| {
                let scale = window.scale_factor();
                let size =
                    size(px(width), px(width * 0.625)).map(|v| DevicePixels((v.0 * scale) as i32));
                let key = AtlasKey::Svg(raster.read(cx).key(size));
                window.sprite_atlas.contains(&key)
            })
        };
        assert_eq!(widths(cx), (160., 160.));

        // Two sizes on, before the first of them is done.
        page.update(cx, |page, _| page.width = 240.);
        assert_eq!(widths(cx), (240., 160.));
        page.update(cx, |page, _| page.width = 320.);
        assert_eq!(widths(cx), (320., 160.));
        assert!(kept(cx, 160.));

        // The first is shown once it's done, and the size it is by now comes next.
        cx.run_until_parked();
        assert_eq!(widths(cx), (320., 240.));
        cx.run_until_parked();
        assert_eq!(widths(cx), (320., 320.));
        assert!(kept(cx, 320.));
        assert!(!kept(cx, 160.) && !kept(cx, 240.));
    }

    #[gpui::test]
    fn a_raster_goes_with_its_owner(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.svg_renderer = crate::SvgRenderer::new(Arc::new(Lines), cx.text_system().clone());
        });
        let (page, ref mut cx) = cx.add_window_view(|window, cx| Page {
            width: 160.,
            raster: Some(cx.new(|cx| SvgRaster::new("lines.svg", window, cx))),
        });
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let key = page.read_with(cx, |page, cx| {
            let raster = page.raster.as_ref().unwrap().read(cx);
            AtlasKey::Svg(raster.key(raster.shown.unwrap()))
        });
        assert!(cx.update(|window, _| window.sprite_atlas.contains(&key)));
        page.update(cx, |page, _| page.raster = None);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(!cx.update(|window, _| window.sprite_atlas.contains(&key)));
    }
}
