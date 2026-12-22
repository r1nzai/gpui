//! What an element painted in one frame, painted again in the next without the element, for it to
//! leave gradually once it's gone.

use std::ops::Range;

use super::Window;

/// What was painted in one frame: see [`Window::record_painted`].
#[derive(Clone, Debug)]
pub struct Painted {
    frame: usize,
    scene: Range<usize>,
    images: Range<usize>,
}

impl Window {
    /// Notes what `paint` paints, for [`Self::paint_again`] in the next frame.
    pub fn record_painted(&mut self, paint: impl FnOnce(&mut Self)) -> Painted {
        self.invalidator.debug_assert_paint();
        let start = (
            self.next_frame.scene.len(),
            self.next_frame.painted_images.len(),
        );
        paint(self);
        Painted {
            frame: self.frames_drawn,
            scene: start.0..self.next_frame.scene.len(),
            images: start.1..self.next_frame.painted_images.len(),
        }
    }

    /// Paints what was painted in the last frame again: only how it looked, nothing in it can be
    /// used. Returns it for the frame after, or `None` when it's from an earlier frame.
    pub fn paint_again(&mut self, painted: &Painted) -> Option<Painted> {
        if painted.frame + 1 != self.frames_drawn
            || painted.scene.end > self.rendered_frame.scene.len()
        {
            return None;
        }
        Some(self.record_painted(|window| {
            window
                .next_frame
                .scene
                .replay(painted.scene.clone(), &window.rendered_frame.scene);
            window
                .next_frame
                .painted_images
                .extend_from_slice(&window.rendered_frame.painted_images[painted.images.clone()]);
        }))
    }
}
