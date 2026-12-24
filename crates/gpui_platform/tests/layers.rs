//! What this fork's renderers draw beside Zed's: backdrops, layers, water and shrunk images.
//! The helpers are those of `renderer.rs`.

use std::rc::Rc;

use anyhow::{Context as _, Result};
use gpui::{
    Backdrop, BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges, Hsla, PaintLayer,
    PlatformHeadlessRenderer, Point, PolychromeSprite, Quad, ScaledPixels, Scene, Shadow, Size,
};

const TOLERANCE: u8 = 3;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn headless_renderer() -> Result<Box<dyn PlatformHeadlessRenderer>> {
    gpui_platform::current_headless_renderer()?.context("this platform has no headless renderer")
}

fn layer(opacity: f32, translation: Point<ScaledPixels>) -> PaintLayer {
    let everything = Bounds {
        origin: Point::default(),
        size: Size {
            width: ScaledPixels(1e6),
            height: ScaledPixels(1e6),
        },
    };
    PaintLayer {
        order: 0,
        bounds: Bounds::default(),
        layer_mask: ContentMask { bounds: everything },
        content_mask: ContentMask { bounds: everything },
        opacity,
        transformation: gpui::TransformationMatrix::unit().translate(translation),
        perspective: [0.0; 2],
        mask_gradient: None,
        shadow: None,
        water: None,
        content: Default::default(),
        mask: None,
    }
}

/// A box-shadow is the gaussian blur of its shape, at the ends and corners of a wide low box
/// (a button's glow) as along its sides.
#[test]
fn blurs_a_shadow_evenly_around_its_shape() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let (width, height) = (200, 140);
    for (w, h, radius, sigma) in [
        (108., 28., 8., 12.),
        (90., 24., 12., 6.),
        (100., 60., 18., 4.),
        (60., 60., 30., 2.),
    ] {
        let bounds = |x: f32, y: f32, w: f32, h: f32| Bounds {
            origin: gpui::point(ScaledPixels(x), ScaledPixels(y)),
            size: gpui::size(ScaledPixels(w), ScaledPixels(h)),
        };
        let everything = bounds(0., 0., width as f32, height as f32);
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0., 0., 200., 140., gpui::black()));
        scene.insert_primitive(Shadow {
            order: 0,
            blur_radius: ScaledPixels(sigma),
            bounds: everything,
            corner_radii: Corners::default(),
            content_mask: ContentMask { bounds: everything },
            color: gpui::white(),
            shape_bounds: bounds(100. - w / 2., 70. - h / 2., w, h),
            shape_corner_radii: Corners::all(ScaledPixels(radius)),
            element_bounds: bounds(-20., -20., 1., 1.),
            inset: false.into(),
            pad: 0,
        });
        scene.finish();
        let image = renderer.render_scene_to_image(&scene, device_size(width, height))?;
        for y in (0..height as usize).step_by(5) {
            for x in (0..width as usize).step_by(5) {
                let from_center = (x as f32 + 0.5 - 100., y as f32 + 0.5 - 70.);
                let blurred = blurred_shape(from_center, (w, h), radius, sigma);
                let [drawn, ..] = rgba_pixel(&image, x, y);
                assert!(
                    (f32::from(drawn) - blurred * 255.).abs() <= f32::from(TOLERANCE),
                    "{w}x{h} rounded {radius} blurred {sigma}, at {from_center:?}: \
                     {drawn}, not {}",
                    blurred * 255.
                );
            }
        }
    }
    Ok(())
}

/// The gaussian blur of a rounded rectangle, summed over its shape.
fn blurred_shape((x, y): (f32, f32), (w, h): (f32, f32), radius: f32, sigma: f32) -> f32 {
    const STEP: f32 = 0.25;
    let gauss = |d: f32| {
        (-d * d / (2. * sigma * sigma)).exp() * STEP / (sigma * (2. * std::f32::consts::PI).sqrt())
    };
    let steps = |length: f32| {
        (0..(length / STEP) as usize).map(move |i| (i as f32 + 0.5) * STEP - length / 2.)
    };
    steps(h)
        .map(|v| {
            let past = (v.abs() - (h / 2. - radius)).max(0.);
            let half = w / 2. - radius + (radius * radius - past * past).sqrt();
            let row: f32 = steps(w)
                .filter(|u| u.abs() <= half)
                .map(|u| gauss(x - u))
                .sum();
            row * gauss(y - v)
        })
        .sum()
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn composites_layers_moved_and_at_their_opacity() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
    scene.push_effects(layer(
        0.5,
        Point {
            x: ScaledPixels(32.),
            y: ScaledPixels(0.),
        },
    ));
    scene.insert_primitive(solid_quad(0.0, 0.0, 32.0, 32.0, gpui::red()));
    scene.pop_effects();
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    assert_pixel(&image, 8, 16, WHITE);
    assert_pixel(&image, 40, 16, [255, 128, 128, 255]);
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn draws_a_layer_in_perspective() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
    scene.push_effects(PaintLayer {
        // Twice as far away at x = 32.
        perspective: [1.0 / 32.0, 0.0],
        ..layer(1.0, Point::default())
    });
    scene.insert_primitive(solid_quad(0.0, 0.0, 16.0, 32.0, gpui::red()));
    scene.insert_primitive(solid_quad(16.0, 0.0, 16.0, 32.0, gpui::blue()));
    scene.pop_effects();
    scene.finish();

    // x lands at x / (1 + x / 32): 16 at 10.7, not halfway to the end's 16.
    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    assert_pixel(&image, 9, 4, RED);
    assert_pixel(&image, 12, 4, BLUE);
    assert_pixel(&image, 20, 4, WHITE);
    // The far edge is half as tall.
    assert_pixel(&image, 14, 12, BLUE);
    assert_pixel(&image, 14, 28, WHITE);
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn keeps_a_still_layer_under_water() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut old = Scene::default();
    old.insert_primitive(solid_quad(0.0, 0.0, 200.0, 40.0, gpui::red()));
    old.finish();
    let old = Rc::new(old);
    let area = Bounds {
        origin: Point::default(),
        size: Size {
            width: ScaledPixels(200.),
            height: ScaledPixels(40.),
        },
    };
    let mut frame = |edge: f32, dir: f32| {
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0.0, 0.0, 200.0, 40.0, gpui::white()));
        scene.insert_primitive(gpui::Primitive::Layer(PaintLayer {
            bounds: area,
            water: Some(gpui::LayerWater {
                place: [0., 20., edge, dir],
                aurora: [[0., 0., 0., 1.], [0.; 4], [0.; 4]],
                area,
                ..Default::default()
            }),
            content: old.clone(),
            ..layer(1.0, Point::default())
        }));
        scene.finish();
        renderer.render_scene_to_image(&scene, device_size(200, 40))
    };
    // The new inside the ring as it spreads, the old outside; the other way as it closes in.
    for (edge, dir, near, far) in [
        (100., 1., WHITE, RED),
        (150., 1., WHITE, RED),
        (100., -1., RED, WHITE),
    ] {
        let image = frame(edge, dir)?;
        assert_pixel(&image, 10, 20, near);
        assert_pixel(&image, 190, 20, far);
    }
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn averages_a_shrunk_image() -> Result<()> {
    let mut renderer = headless_renderer()?;
    // Columns of three red texels and a blue one (BGRA), drawn at a quarter of the size.
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|i| {
            if i % 4 == 3 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        })
        .collect();
    let tile = renderer
        .sprite_atlas()
        .get_or_insert_with(
            gpui::AtlasKey::Image(gpui::RenderImageParams {
                image_id: gpui::ImageId(1),
                frame_index: 0,
            }),
            &mut || Ok(Some((device_size(64, 64), pixels.as_slice().into()))),
        )?
        .expect("a tile");
    let bounds = Bounds {
        origin: Point::default(),
        size: Size {
            width: ScaledPixels(16.0),
            height: ScaledPixels(16.0),
        },
    };
    let mut scene = Scene::default();
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        pad: 0,
        tile,
        grayscale: false.into(),
        opacity: 1.0,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners::default(),
    });
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(16, 16))?;
    assert_pixel(&image, 0, 0, [191, 0, 64, 255]);
    assert_pixel(&image, 8, 8, [191, 0, 64, 255]);
    assert_pixel(&image, 15, 15, [191, 0, 64, 255]);
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn reuses_layer_textures_of_other_sizes() -> Result<()> {
    let mut renderer = headless_renderer()?;
    for size in [32.0, 16.0] {
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
        scene.push_effects(layer(1.0, Point::default()));
        scene.insert_primitive(solid_quad(0.0, 0.0, size, size, gpui::red()));
        scene.pop_effects();
        scene.finish();

        let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
        assert_pixel(&image, 4, 4, RED);
        assert_pixel(&image, 40, 16, WHITE);
    }
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn clips_a_stroked_path_to_its_mask() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut builder = gpui::PathBuilder::stroke(gpui::px(4.0));
    for (i, x) in [4.0, 20.0, 36.0, 52.0, 60.0].into_iter().enumerate() {
        let at = gpui::point(gpui::px(x), gpui::px(16.0));
        if i == 0 {
            builder.move_to(at)
        } else {
            builder.line_to(at)
        }
    }
    let mask = gpui::ContentMask {
        bounds: gpui::Bounds::from_corners(
            gpui::point(gpui::px(2.0), gpui::px(-100.0)),
            gpui::point(gpui::px(48.0), gpui::px(200.0)),
        ),
    };
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
    scene.insert_primitive(gpui::PaintedPath::new(
        builder.build()?,
        1.0,
        mask,
        gpui::red().into(),
    ));
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    assert_pixel(&image, 10, 16, RED);
    assert_pixel(&image, 44, 16, RED);
    assert_pixel(&image, 56, 16, WHITE);
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no layers yet")]
fn draws_a_layer_shadow_under_it() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
    scene.push_effects(PaintLayer {
        shadow: Some(gpui::LayerShadow {
            color: gpui::black(),
            blur: 0.0,
            offset: Point {
                x: ScaledPixels(16.),
                y: ScaledPixels(0.),
            },
        }),
        ..layer(1.0, Point::default())
    });
    scene.insert_primitive(solid_quad(8.0, 8.0, 16.0, 16.0, gpui::red()));
    scene.pop_effects();
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    assert_pixel(&image, 16, 16, RED);
    assert_pixel(&image, 30, 16, BLACK);
    assert_pixel(&image, 44, 16, WHITE);
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no backdrops yet")]
fn a_backdrop_blurs_all_it_shows_and_nothing_else() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let (width, height) = (203, 121);
    let mut draw = |color: Hsla, backdrop: Backdrop| {
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0.0, 0.0, 203.0, 121.0, color));
        scene.insert_primitive(backdrop);
        scene.finish();
        renderer.render_scene_to_image(&scene, device_size(width, height))
    };
    let whole = area(0.0, 0.0, 203.0, 121.0);
    for (bounds, clip) in [
        (area(60.0, 40.0, 50.0, 30.0), whole),
        (area(61.25, 40.5, 47.5, 31.25), whole),
        (area(0.0, 0.0, 40.0, 121.0), whole),
        (area(-30.0, -20.0, 80.0, 50.0), whole),
        (area(170.0, 100.0, 90.0, 90.0), whole),
        (area(100.0, 60.0, 2.0, 2.0), whole),
        (area(20.0, 20.0, 160.0, 80.0), area(90.0, 50.0, 7.0, 5.0)),
        (
            area(-40.0, -40.0, 300.0, 300.0),
            area(196.0, 0.0, 30.0, 9.0),
        ),
    ] {
        for blur in [1.0, 24.0, 90.0] {
            // Leaves blue wherever the blur works, which red must not mix with.
            draw(gpui::blue(), backdrop(whole, whole, 24.0))?;
            let image = draw(gpui::red(), backdrop(bounds, clip, blur))?;
            let mixed = image
                .pixels()
                .iter()
                .find(|pixel| **pixel != [0, 0, 255, 255]);
            assert_eq!(mixed, None, "{bounds:?} in {clip:?}, blurred by {blur}");
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no backdrops yet")]
fn a_backdrop_looks_the_same_clipped() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let mut draw = |clip| {
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0.0, 0.0, 160.0, 120.0, gpui::white()));
        for stripe in 0..16 {
            let x = stripe as f32 * 10.0;
            scene.insert_primitive(solid_quad(x, x / 2.0, 5.0, 60.0, gpui::blue()));
            scene.insert_primitive(solid_quad(0.0, x * 0.7, 160.0, 3.0, gpui::red()));
        }
        scene.insert_primitive(backdrop(area(20.0, 10.0, 120.0, 90.0), clip, 12.0));
        scene.finish();
        renderer.render_scene_to_image(&scene, device_size(160, 120))
    };
    let whole = draw(area(0.0, 0.0, 160.0, 120.0))?;
    let clipped = draw(area(70.0, 45.0, 21.0, 13.0))?;
    for y in 45..58 {
        for x in 70..91 {
            let expected = rgba_pixel(&whole, x, y);
            assert_eq!(rgba_pixel(&clipped, x, y), expected, "at ({x}, {y})");
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "Metal draws no backdrops yet")]
fn a_slight_blur_shows_nothing_painted_after_it() -> Result<()> {
    let mut renderer = headless_renderer()?;
    let whole = area(0.0, 0.0, 64.0, 32.0);
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 64.0, 32.0, gpui::white()));
    scene.insert_primitive(backdrop(area(9.0, 0.0, 24.0, 32.0), whole, 0.5));
    scene.insert_primitive(solid_quad(35.0, 0.0, 8.0, 32.0, gpui::black()));
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    for x in 9..33 {
        assert_eq!(rgba_pixel(&image, x, 16), WHITE, "at {x}");
    }
    assert_pixel(&image, 38, 16, BLACK);
    Ok(())
}

fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds {
        origin: Point {
            x: x.into(),
            y: y.into(),
        },
        size: Size {
            width: width.into(),
            height: height.into(),
        },
    }
}

fn backdrop(bounds: Bounds<ScaledPixels>, clip: Bounds<ScaledPixels>, blur: f32) -> Backdrop {
    Backdrop {
        order: 0,
        blur,
        saturation: 1.0,
        opacity: 1.0,
        bounds,
        content_mask: ContentMask { bounds: clip },
        corner_radii: Corners::default(),
    }
}

fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
    Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    }
}

fn solid_quad(x: f32, y: f32, width: f32, height: f32, color: Hsla) -> Quad {
    let bounds = Bounds {
        origin: Point {
            x: x.into(),
            y: y.into(),
        },
        size: Size {
            width: width.into(),
            height: height.into(),
        },
    };
    Quad {
        order: 0,
        border_style: BorderStyle::Solid,
        bounds,
        content_mask: ContentMask { bounds },
        background: color.into(),
        border_color: color,
        corner_radii: Corners::default(),
        border_widths: Edges::default(),
        background_clip: Default::default(),
        pad: [0; 3],
    }
}

fn rgba_pixel(image: &gpui::BgraImage, x: usize, y: usize) -> [u8; 4] {
    let [blue, green, red, alpha] = image.pixels()[y * usize::from(image.size().width) + x];
    [red, green, blue, alpha]
}

#[track_caller]
fn assert_pixel(image: &gpui::BgraImage, x: usize, y: usize, expected: [u8; 4]) {
    let actual = rgba_pixel(image, x, y);
    assert!(
        colors_match(actual, expected),
        "pixel ({x}, {y}) was {actual:?}, expected {expected:?}"
    );
}

fn colors_match(actual: [u8; 4], expected: [u8; 4]) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(actual, expected)| actual.abs_diff(expected) <= TOLERANCE)
}
