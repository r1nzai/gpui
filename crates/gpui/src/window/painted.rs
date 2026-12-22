//! What an element painted in one frame, painted again in the next without the element, for it to
//! leave gradually once it's gone.

use super::{Window, frame_records::FrameRecordId};

/// What was painted in one frame: see [`Window::record_painted`].
#[derive(Clone, Debug)]
pub struct Painted {
    record: FrameRecordId,
}

impl Window {
    /// Notes what `paint` paints, for [`Self::paint_again`] in the next frame.
    pub fn record_painted(&mut self, paint: impl FnOnce(&mut Self)) -> Painted {
        self.invalidator.debug_assert_paint();
        let record = self.rendered_frame.records.allocate_painted();
        self.record_paint(record, paint);
        Painted { record }
    }

    /// Paints what was painted in the last frame again: only how it looked, nothing in it can be
    /// used. Returns it for the frame after, or `None` when it's from an earlier frame.
    pub fn paint_again(&mut self, painted: &Painted) -> Option<Painted> {
        let records = &self.rendered_frame.records;
        if !records.is_reusable(painted.record) {
            return None;
        }
        Some(self.record_painted(|window| window.rendered_frame.records.paint_look(painted.record)))
    }
}
