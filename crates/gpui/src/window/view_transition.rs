//! Changing what a window shows under a still picture of how it was, as the web's view
//! transitions do, with the new spreading over the old like water.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use super::{HitTest, Window};
use crate::{
    App, Bounds, ContentMask, Corners, LayerWater, PaintLayer, Pixels, Point, Primitive, Rgba,
    ScaledPixels, Scene, Size, TransformationMatrix, point, px,
};

/// One moment of a view transition: a drop fallen into water at `from`, the ring's edge between
/// what the window showed before (kept still) and what it shows now.
#[derive(Clone, Copy, Debug)]
pub struct Water {
    /// The part of the window that changes; the rest is as it is now.
    pub area: Bounds<Pixels>,
    /// The area's corners.
    pub corner_radii: Corners<Pixels>,
    /// Where the drop falls.
    pub from: Point<Pixels>,
    /// How far from there the ring's edge is.
    pub edge: Pixels,
    /// Whether the edge closes in, with the old inside it, rather than spreading out over it.
    pub closing: bool,
    /// Seconds since the drop fell.
    pub time: f32,
    /// Where the edge's waves start, in radians.
    pub seed: f32,
    /// How high the ripples are.
    pub strength: f32,
    /// How much of the edge's sheen shows, 0 to 1.
    pub prism: f32,
    /// The colours that drift round the ring.
    pub aurora: [Rgba; 3],
}

impl Water {
    fn scale(&self, factor: f32) -> LayerWater {
        let color = |i: usize, w: f32| {
            let Rgba { r, g, b, .. } = self.aurora[i];
            [r, g, b, w]
        };
        LayerWater {
            place: [
                self.from.x.0,
                self.from.y.0,
                self.edge.0,
                if self.closing { -1. } else { 1. },
            ],
            play: [self.time, self.seed, self.strength, self.prism],
            aurora: [color(0, factor), color(1, 0.), color(2, 0.)],
            area: self.area.scale(factor),
            corner_radii: self.corner_radii.scale(factor),
        }
    }
}

type Frame = Box<dyn Fn(Duration, &App) -> Option<Water>>;

pub(super) enum ViewTransition {
    /// Waiting for a frame drawn with nothing under the pointer, the one kept still.
    Capturing {
        drawn: bool,
        change: Box<dyn FnOnce(&mut Window, &mut App) -> Frame>,
    },
    Running {
        still: Option<Still>,
        /// When its first frame was shown.
        started: Option<Instant>,
        frame: Frame,
    },
}

pub(super) struct Still {
    scene: Rc<Scene>,
    viewport: Size<Pixels>,
    scale_factor: f32,
}

impl Window {
    /// Changes what the window shows with `change`, under a still picture of how it was. What
    /// `change` returns gives the water between the two at each moment after, until `None`.
    ///
    /// Nothing is under the pointer while it runs, and colours change at once. A transition
    /// still running is cut short.
    pub fn view_transition<F>(
        &mut self,
        cx: &mut App,
        change: impl FnOnce(&mut Window, &mut App) -> F + 'static,
    ) where
        F: Fn(Duration, &App) -> Option<Water> + 'static,
    {
        self.end_view_transition(cx);
        self.view_transition = Some(ViewTransition::Capturing {
            drawn: false,
            change: Box::new(move |window, cx| Box::new(change(window, cx))),
        });
        self.view_transition_id += 1;
        self.refresh();
        self.schedule_view_transition_step();
    }

    /// Whether a [`Self::view_transition`] is under way.
    pub fn in_view_transition(&self) -> bool {
        self.view_transition.is_some()
    }

    pub(super) fn end_view_transition(&mut self, cx: &mut App) {
        let Some(transition) = self.view_transition.take() else {
            return;
        };
        if let ViewTransition::Capturing { change, .. } = transition {
            let _ = change(self, cx);
        }
        self.refresh();
    }

    fn schedule_view_transition_step(&self) {
        let id = self.view_transition_id;
        self.on_next_frame(move |window, cx| {
            if window.view_transition_id == id {
                window.step_view_transition(cx);
            }
        });
    }

    fn step_view_transition(&mut self, cx: &mut App) {
        match self.view_transition.take() {
            None => return,
            Some(ViewTransition::Capturing {
                drawn: true,
                change,
            }) => {
                let frame = change(self, cx);
                self.view_transition = Some(ViewTransition::Running {
                    still: None,
                    started: None,
                    frame,
                });
                self.refresh();
            }
            Some(ViewTransition::Running {
                still: still @ Some(_),
                started,
                frame,
            }) => {
                let now = cx.background_executor().now();
                let started = started.unwrap_or(now);
                let Some(water) = frame(now.saturating_duration_since(started), cx) else {
                    self.refresh();
                    return;
                };
                // Only the water moves: what's under it needn't be drawn again.
                self.rendered_frame
                    .scene
                    .set_water(water.scale(self.scale_factor()));
                self.needs_present.set(true);
                self.view_transition = Some(ViewTransition::Running {
                    still,
                    started: Some(started),
                    frame,
                });
            }
            waiting => self.view_transition = waiting,
        }
        self.schedule_view_transition_step();
    }

    pub(super) fn hit_test_pointer(
        &self,
        hit_test: impl FnOnce(Point<Pixels>) -> HitTest,
    ) -> HitTest {
        if self.view_transition.is_some() {
            HitTest::default()
        } else {
            hit_test(self.mouse_position)
        }
    }

    /// Keeps the last frame still, before the first one that shows the change. Returns whether
    /// it did.
    pub(super) fn capture_still(&mut self) -> bool {
        let (viewport, scale_factor) = (self.viewport_size, self.scale_factor());
        let Some(ViewTransition::Running { still, .. }) = &mut self.view_transition else {
            return false;
        };
        if let Some(still) = still {
            if still.viewport != viewport || still.scale_factor != scale_factor {
                self.view_transition = None;
            }
            return false;
        }
        *still = Some(Still {
            scene: Rc::new(std::mem::take(&mut self.rendered_frame.scene)),
            viewport,
            scale_factor,
        });
        // Nothing can be reused from a frame whose scene is gone.
        self.refreshing = true;
        true
    }

    pub(super) fn paint_view_transition(&mut self, cx: &App) {
        let scale_factor = self.scale_factor();
        let (still, water) = match &mut self.view_transition {
            Some(ViewTransition::Capturing { drawn, .. }) => {
                *drawn = true;
                return;
            }
            Some(ViewTransition::Running {
                still: Some(still),
                started,
                frame,
            }) => {
                let now = cx.background_executor().now();
                let elapsed = started.map_or(Duration::ZERO, |s| now.saturating_duration_since(s));
                let Some(water) = frame(elapsed, cx) else {
                    return;
                };
                (still.scene.clone(), water)
            }
            _ => return,
        };
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: self.viewport_size,
        }
        .scale(scale_factor)
        .map(|x| ScaledPixels(x.0.round()));
        let mask = ContentMask { bounds };
        self.next_frame
            .scene
            .insert_primitive(Primitive::Layer(PaintLayer {
                order: 0,
                bounds,
                layer_mask: mask.clone(),
                content_mask: mask,
                opacity: 1.,
                transformation: TransformationMatrix::unit(),
                perspective: [0.; 2],
                mask_gradient: None,
                shadow: None,
                water: Some(water.scale(scale_factor)),
                content: still,
                mask: None,
            }));
    }
}
