use refineable::Refineable as _;

use crate::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Style, StyleRefinement, Styled, Window,
    relative,
};

/// Shows `child` `zoom` times its size, as CSS's `scale` from its top left corner: text and all are
/// drawn at the size they're shown, and pressed where they're shown. See [`Window::with_zoom`].
///
/// It fills its parent unless sized otherwise with the [`Styled`] methods, and `child` is laid out
/// in that size divided by `zoom`.
pub fn zoomed(zoom: f32, child: impl IntoElement) -> Zoomed {
    let mut style = StyleRefinement::default();
    style.size.width = Some(relative(1.).into());
    style.size.height = Some(relative(1.).into());
    Zoomed {
        zoom,
        child: child.into_any_element(),
        style,
    }
}

/// See [`zoomed`].
pub struct Zoomed {
    zoom: f32,
    child: AnyElement,
    style: StyleRefinement,
}

impl Styled for Zoomed {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Element for Zoomed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.refine(&self.style);
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_zoom(self.zoom, |window| {
            let inside = bounds.map(|v| v / self.zoom);
            let space = inside.size.map(AvailableSpace::Definite);
            self.child
                .prepaint_as_root(inside.origin, space, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_zoom(self.zoom, |window| self.child.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;
    use crate::{
        Context, InteractiveElement, Modifiers, MouseButton, ParentElement, Render, TestAppContext,
        div, point, px,
    };

    type Heard = Rc<RefCell<Vec<crate::Point<Pixels>>>>;

    struct Twice(Heard);

    impl Render for Twice {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let heard = self.0.clone();
            div().size_full().pl(px(10.)).pt(px(20.)).child(
                div().size(px(100.)).child(zoomed(
                    2.,
                    div()
                        .debug_selector(|| "small".into())
                        .absolute()
                        .left(px(5.))
                        .top(px(5.))
                        .size(px(10.))
                        .on_mouse_down(MouseButton::Left, move |event, window, _| {
                            assert_eq!(window.mouse_position(), event.position);
                            assert_eq!(window.zoom(), 2.);
                            heard.borrow_mut().push(event.position);
                        }),
                )),
            )
        }
    }

    #[crate::test]
    fn what_is_zoomed_is_pressed_where_it_shows(cx: &mut TestAppContext) {
        let heard = Heard::default();
        let (_, mut cx) = cx.add_window_view({
            let heard = heard.clone();
            |_, _| Twice(heard)
        });
        // Shown from (20, 30), 20px a side; in its own units, from (10, 15).
        for (x, y) in [(19., 31.), (21., 31.), (39., 49.), (41., 49.)] {
            cx.simulate_click(point(px(x), px(y)), Modifiers::default());
        }
        assert_eq!(
            *heard.borrow(),
            [point(px(10.5), px(15.5)), point(px(19.5), px(24.5))]
        );
        cx.update(|window, _| assert_eq!(window.zoom(), 1.));
    }

    #[crate::test]
    fn a_page_zoom_shows_the_whole_window_larger(cx: &mut TestAppContext) {
        let heard = Heard::default();
        let (_, mut cx) = cx.add_window_view({
            let heard = heard.clone();
            |_, _| Twice(heard)
        });
        let (room, scale, place) = cx.update(|window, _| {
            (
                window.viewport_size(),
                window.scale_factor(),
                window.bounds(),
            )
        });
        cx.update(|window, cx| window.set_page_zoom(0.8, cx));
        cx.run_until_parked();
        cx.update(|window, _| {
            assert_eq!(window.viewport_size(), room.map(|v| v / 0.8));
            assert_eq!(window.scale_factor(), scale * 0.8);
            assert_eq!(window.bounds(), place, "it stays where it is on the screen");
        });
        // Shown from (16, 24), 16px a side; a listener hears its own units, as before.
        for (x, y) in [(15., 25.), (17., 25.), (31., 39.), (33., 39.)] {
            cx.simulate_click(point(px(x), px(y)), Modifiers::default());
        }
        let heard: Vec<_> = (heard.borrow().iter())
            .map(|at| (at.x.0 * 100.).round() / 100.)
            .collect();
        assert_eq!(heard, [10.63, 19.38]);

        cx.update(|window, cx| {
            window.resize(room);
            window.bounds_changed(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(
                window.viewport_size(),
                room,
                "a size asked for in its own units"
            );
            window.set_page_zoom(1., cx);
            assert_eq!(window.viewport_size(), room.map(|v| v * 0.8));
            assert_eq!(window.scale_factor(), scale);
        });
    }

    #[crate::test]
    fn a_view_that_observes_the_bounds_can_zoom_its_window(cx: &mut TestAppContext) {
        struct Observer {
            seen: Vec<crate::Size<crate::Pixels>>,
            _bounds: crate::Subscription,
        }
        impl Render for Observer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }
        let (view, mut cx) = cx.add_window_view(|window, cx| Observer {
            seen: Vec::new(),
            _bounds: cx.observe_window_bounds(window, |this: &mut Observer, window, _| {
                this.seen.push(window.viewport_size());
            }),
        });
        let room = cx.update(|window, _| window.viewport_size());
        view.update(&mut cx, |view, _| view.seen.clear());
        cx.update(|window, cx| {
            view.update(cx, |_, cx| {
                window.set_page_zoom(0.8, cx);
                assert_eq!(window.viewport_size(), room.map(|v| v / 0.8));
            });
        });
        cx.run_until_parked();
        view.update(&mut cx, |view, _| {
            assert_eq!(view.seen, [room.map(|v| v / 0.8)]);
        });
    }
}
