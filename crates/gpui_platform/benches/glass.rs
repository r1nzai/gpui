//! What backdrop blur, layers and shadows cost the GPU, over an app-like page: `cargo bench --bench glass`
//! prints each scene's median GPU time and shaded pixels, and how the medians of several
//! rounds spread.
//!
//! `cargo bench --bench glass -- <directory>` instead writes seeded random scenes' pixels there,
//! to compare byte for byte with another version's.

use std::{env, fs, path::Path, time::Duration};

use anyhow::{Context as _, Result};
use gpui::{
    AtlasKey, AtlasTile, Backdrop, Background, BorderStyle, Bounds, ContentMask, Corners,
    DevicePixels, Edges, Hsla, ImageId, LayerShadow, PaintLayer, PlatformHeadlessRenderer,
    PolychromeSprite, Quad, RenderImageParams, ScaledPixels, Scene, Shadow, Size,
    TransformationMatrix, hsla, point, size,
};

const ROUNDS: usize = 7;
const FRAMES: usize = 300;
const WARM_UP_FRAMES: usize = 60;
const NOISE_SIZE: i32 = 256;
const SEEDS: u64 = 400;

fn main() -> Result<()> {
    let mut renderer = gpui_platform::current_headless_renderer()?
        .context("this platform has no headless renderer")?;
    let noise = noise_tile(&mut *renderer)?;
    // Cargo passes `--bench`.
    match env::args()
        .skip(1)
        .find(|argument| !argument.starts_with('-'))
    {
        Some(directory) => dump(&mut *renderer, &noise, Path::new(&directory)),
        None => measure(&mut *renderer, &noise),
    }
}

fn measure(renderer: &mut dyn PlatformHeadlessRenderer, noise: &AtlasTile) -> Result<()> {
    for (width, height) in [(1160, 820), (3840, 2160)] {
        let scenes = scenes(noise, width as f32, height as f32);
        let mut medians = vec![Vec::new(); scenes.len()];
        let mut shaded = vec![0; scenes.len()];
        for _ in 0..ROUNDS {
            for (index, (_, scene)) in scenes.iter().enumerate() {
                for _ in 0..WARM_UP_FRAMES {
                    renderer.render_scene(scene, device_size(width, height))?;
                }
                renderer.take_gpu_stats()?;
                for _ in 0..FRAMES {
                    renderer.render_scene(scene, device_size(width, height))?;
                }
                let mut stats = renderer.take_gpu_stats()?;
                stats.frame_times.sort();
                if let Some(median) = stats.frame_times.get(stats.frame_times.len() / 2) {
                    medians[index].push(*median);
                }
                shaded[index] = stats
                    .fragment_shader_invocations
                    .last()
                    .copied()
                    .unwrap_or(0);
            }
        }
        for (index, (name, _)) in scenes.iter().enumerate() {
            let medians = &mut medians[index];
            medians.sort();
            let micros = |time: Option<&Duration>| time.map_or(0., |time| time.as_secs_f64() * 1e6);
            println!(
                "{width}x{height} {name:<22} {:>8.1} us ({:.1} to {:.1})  {:>9} shaded",
                micros(medians.get(medians.len() / 2)),
                micros(medians.first()),
                micros(medians.last()),
                shaded[index],
            );
        }
    }
    Ok(())
}

fn scenes(noise: &AtlasTile, width: f32, height: f32) -> Vec<(&'static str, Scene)> {
    let panel = |x: f32, y: f32| glass(x, y, 360., 240., 24.);
    let popup = |scene: &mut Scene| {
        for row in 0..12 {
            let y = 200. + row as f32 * 32.;
            scene.insert_primitive(quad(400., y, 320., 31., hsla(0.7, 0.3, 0.2, 1.), 0.));
            scene.insert_primitive(quad(416., y + 8., 200., 14., hsla(0.7, 0.3, 0.8, 1.), 4.));
        }
    };
    let scene = |draw: &dyn Fn(&mut Scene)| {
        let mut scene = Scene::default();
        page(&mut scene, noise, width, height);
        draw(&mut scene);
        scene.finish();
        scene
    };
    vec![
        ("no glass", scene(&|_| {})),
        (
            "glowing cards",
            scene(&|scene| {
                for at in 0..12 {
                    let (x, y) = (40. + (at % 4) as f32 * 270., 60. + (at / 4) as f32 * 220.);
                    scene.insert_primitive(glow(rectangle(x, y, 240., 180.), 18.));
                    scene.insert_primitive(glow(rectangle(x + 60., y + 120., 120., 40.), 12.));
                }
            }),
        ),
        (
            "one panel",
            scene(&|scene| scene.insert_primitive(panel(300., 200.))),
        ),
        (
            "three panels",
            scene(&|scene| {
                for (x, y) in [(40., 60.), (440., 300.), (780., 540.)] {
                    scene.insert_primitive(panel(x, y));
                }
            }),
        ),
        (
            "sidebar and header",
            scene(&|scene| {
                scene.insert_primitive(glass(0., 0., 260., height, 24.));
                scene.insert_primitive(glass(260., 0., width - 260., 56., 24.));
            }),
        ),
        (
            "fading popup",
            scene(&|scene| {
                scene.push_effects(layer(0.6));
                popup(scene);
                scene.pop_effects();
            }),
        ),
        (
            "popup with a shadow",
            scene(&|scene| {
                scene.push_effects(PaintLayer {
                    shadow: Some(LayerShadow {
                        color: gpui::black(),
                        blur: 8.,
                        offset: point(ScaledPixels(0.), ScaledPixels(4.)),
                    }),
                    ..layer(0.6)
                });
                popup(scene);
                scene.pop_effects();
            }),
        ),
        (
            "invisible popup",
            scene(&|scene| {
                scene.push_effects(layer(0.));
                popup(scene);
                scene.pop_effects();
            }),
        ),
    ]
}

/// Rows of cards and lines over a noisy picture, as much as an app's page draws.
fn page(scene: &mut Scene, noise: &AtlasTile, width: f32, height: f32) {
    scene.insert_primitive(quad(0., 0., width, height, hsla(0.7, 0.3, 0.1, 1.), 0.));
    scene.insert_primitive(sprite(noise, 0., 0., width, height));
    for row in 0..(height / 90.) as usize {
        for column in 0..(width / 190.) as usize {
            let (x, y) = (column as f32 * 190. + 8., row as f32 * 90. + 8.);
            let hue = (row * 7 + column * 3) as f32 % 10. / 10.;
            scene.insert_primitive(quad(x, y, 180., 80., hsla(hue, 0.6, 0.4, 0.8), 12.));
            scene.insert_primitive(quad(x + 12., y + 12., 120., 12., gpui::white(), 3.));
            scene.insert_primitive(quad(x + 12., y + 32., 90., 8., gpui::black(), 0.));
        }
    }
}

fn dump(
    renderer: &mut dyn PlatformHeadlessRenderer,
    noise: &AtlasTile,
    directory: &Path,
) -> Result<()> {
    fs::create_dir_all(directory)?;
    for (width, height) in [(1160, 820), (997, 613), (61, 47)] {
        // One renderer draws them all, so what a scene leaves behind can show in the next.
        for seed in 0..SEEDS {
            let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5bd1_e995);
            let mut scene = Scene::default();
            page(&mut scene, noise, width as f32, height as f32);
            random.paint(&mut scene, noise, width as f32, height as f32, 0);
            scene.finish();
            let image = renderer.render_scene_to_image(&scene, device_size(width, height))?;
            let pixels = image.pixels().as_flattened();
            fs::write(
                directory.join(format!("{width}x{height}-{seed}.bgra")),
                pixels,
            )?;
        }
    }
    Ok(())
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A rectangle of any size, that may reach past the frame, at whole, scaled or any places.
    fn rectangle(&mut self, width: f32, height: f32) -> Bounds<ScaledPixels> {
        let step = [1., 1.25, 1.5, 0.][self.below(4) as usize];
        let snap = |value: f32| match step {
            0. => value,
            step => (value / step).round() * step,
        };
        let full = self.below(6) == 0;
        let x = snap(self.between(-0.3, 0.95) * width);
        let y = if full {
            0.
        } else {
            snap(self.between(-0.3, 0.95) * height)
        };
        let w = snap(self.between(0.01, 0.6) * width).max(1.);
        let h = if full {
            height
        } else {
            snap(self.between(0.01, 0.6) * height).max(1.)
        };
        rectangle(x, y, w, h)
    }

    fn paint(&mut self, scene: &mut Scene, noise: &AtlasTile, width: f32, height: f32, depth: u32) {
        for _ in 0..[8, 4, 3][depth as usize] + self.below(5) {
            let bounds = self.rectangle(width, height);
            let (x, y) = (bounds.origin.x.0, bounds.origin.y.0);
            let (w, h) = (bounds.size.width.0, bounds.size.height.0);
            match self.below(if depth < 2 { 9 } else { 6 }) {
                0 => {
                    let color = hsla(self.between(0., 1.), 0.8, 0.5, self.between(0.1, 0.5));
                    scene.insert_primitive(quad(x, y, w, h, color, self.between(0., 20.)));
                }
                1 => scene.insert_primitive(sprite(noise, x, y, w, h)),
                2..=5 => {
                    let mut glass = glass(x, y, w, h, 0.);
                    glass.blur = match self.below(6) {
                        0 => 0.,
                        1 => self.between(60., 120.),
                        _ => self.between(0.5, 40.),
                    };
                    glass.opacity = [1., 1., 0.4, 0.][self.below(4) as usize];
                    glass.saturation = self.between(0.5, 2.);
                    glass.corner_radii = Corners::all(ScaledPixels(self.between(0., 24.)));
                    if self.below(2) == 0 {
                        glass.content_mask.bounds = self.rectangle(width, height);
                    }
                    scene.insert_primitive(glass);
                }
                _ => {
                    let mut effects = layer([1., 0.5, 0.][self.below(3) as usize]);
                    if self.below(2) == 0 {
                        effects.transformation = TransformationMatrix::unit().translate(point(
                            ScaledPixels(self.between(-50., 50.)),
                            ScaledPixels(self.between(-50., 50.)),
                        ));
                    }
                    if self.below(3) == 0 {
                        effects.perspective = [self.between(0., 0.0005), 0.];
                    }
                    if self.below(3) == 0 {
                        effects.shadow = Some(LayerShadow {
                            color: gpui::black(),
                            blur: self.between(0., 12.),
                            offset: point(ScaledPixels(3.), ScaledPixels(self.between(-9., 9.))),
                        });
                    }
                    if self.below(3) == 0 {
                        effects.layer_mask.bounds = self.rectangle(width, height);
                    }
                    if self.below(3) == 0 {
                        effects.content_mask.bounds = self.rectangle(width, height);
                    }
                    if self.below(4) == 0 {
                        let fade: Background = gpui::red().opacity(0.5).into();
                        effects.mask_gradient = Some((bounds, fade));
                    }
                    let masked = self.below(4) == 0;
                    scene.push_effects(effects);
                    self.paint(scene, noise, width, height, depth + 1);
                    if masked {
                        scene.start_mask();
                        scene.insert_primitive(quad(x, y, w, h, gpui::black(), 9.));
                    }
                    scene.pop_effects();
                }
            }
        }
    }
}

fn noise_tile(renderer: &mut dyn PlatformHeadlessRenderer) -> Result<AtlasTile> {
    let mut random = Random(1);
    let pixels = (0..NOISE_SIZE * NOISE_SIZE)
        .flat_map(|_| {
            let [blue, green, red, ..] = random.next().to_le_bytes();
            [blue, green, red, 255]
        })
        .collect::<Vec<_>>();
    let key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(1),
        frame_index: 0,
    });
    renderer
        .sprite_atlas()
        .get_or_insert_with(key, &mut || {
            Ok(Some((
                device_size(NOISE_SIZE, NOISE_SIZE),
                pixels.as_slice().into(),
            )))
        })?
        .context("the atlas has no room")
}

fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
    size(DevicePixels(width), DevicePixels(height))
}

fn rectangle(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(width), ScaledPixels(height)),
    )
}

fn everything() -> ContentMask<ScaledPixels> {
    ContentMask {
        bounds: rectangle(-1e6, -1e6, 2e6, 2e6),
    }
}

fn quad(x: f32, y: f32, width: f32, height: f32, color: Hsla, radius: f32) -> Quad {
    Quad {
        order: 0,
        border_style: BorderStyle::Solid,
        bounds: rectangle(x, y, width, height),
        content_mask: everything(),
        background: color.into(),
        border_color: color,
        corner_radii: Corners::all(ScaledPixels(radius)),
        border_widths: Edges::default(),
        background_clip: Default::default(),
        pad: [0; 3],
    }
}

fn glow(bounds: Bounds<ScaledPixels>, sigma: f32) -> Shadow {
    Shadow {
        order: 0,
        blur_radius: ScaledPixels(sigma),
        bounds: bounds.dilate(ScaledPixels(sigma * 3.)),
        corner_radii: Corners::all(ScaledPixels(16.)),
        content_mask: everything(),
        color: hsla(0.7, 0.9, 0.6, 0.5),
        shape_bounds: bounds,
        shape_corner_radii: Corners::all(ScaledPixels(16.)),
        element_bounds: bounds,
        inset: false.into(),
        pad: 0,
    }
}

fn sprite(tile: &AtlasTile, x: f32, y: f32, width: f32, height: f32) -> PolychromeSprite {
    PolychromeSprite {
        order: 0,
        pad: 0,
        tile: *tile,
        grayscale: false.into(),
        opacity: 1.,
        bounds: rectangle(x, y, width, height),
        content_mask: everything(),
        corner_radii: Corners::default(),
    }
}

fn glass(x: f32, y: f32, width: f32, height: f32, blur: f32) -> Backdrop {
    Backdrop {
        order: 0,
        blur,
        saturation: 1.4,
        opacity: 1.,
        bounds: rectangle(x, y, width, height),
        content_mask: everything(),
        corner_radii: Corners::all(ScaledPixels(16.)),
    }
}

fn layer(opacity: f32) -> PaintLayer {
    PaintLayer {
        order: 0,
        bounds: Bounds::default(),
        layer_mask: everything(),
        content_mask: everything(),
        opacity,
        transformation: TransformationMatrix::unit(),
        perspective: [0.; 2],
        mask_gradient: None,
        shadow: None,
        water: None,
        content: Default::default(),
        mask: None,
    }
}
