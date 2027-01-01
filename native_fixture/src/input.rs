//! Physical pointer state only. It never creates or validates broker stamps.
//! The exact opaque stamp is supplied by the successfully presented host view.
type Point = (i32, i32);

pub(crate) struct Pointer<S> {
    cursor: Option<Point>,
    pressed: Option<(S, Point)>,
}
impl<S> Default for Pointer<S> {
    fn default() -> Self {
        Self {
            cursor: None,
            pressed: None,
        }
    }
}
impl<S> Pointer<S> {
    pub(crate) fn cursor(&self) -> Option<Point> {
        self.cursor
    }
    pub(crate) fn capture(&mut self, stamp: Option<S>, pos: Point) {
        self.pressed = stamp.map(|stamp| (stamp, pos));
    }
    pub(crate) fn take(&mut self) -> Option<(S, Point)> {
        self.pressed.take()
    }
    pub(crate) fn invalidate(&mut self) {
        self.cursor = None;
        self.pressed = None;
    }
    pub(crate) fn moved(&mut self, x: f64, y: f64, width: u32, height: u32) {
        if x.is_finite()
            && y.is_finite()
            && x >= 0.
            && y >= 0.
            && x < f64::from(width)
            && y < f64::from(height)
        {
            self.cursor = Some((x as i32, y as i32));
        } else {
            // An outside/invalid event cannot be followed by an in-bounds
            // release that reuses the old captured press.
            self.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_or_focus_invalidation_requires_a_fresh_cursor_and_press() {
        let mut p = Pointer::default();
        p.moved(40., 25., 640, 480);
        p.capture(Some(1u8), p.cursor().unwrap());
        p.invalidate();
        // A newly presented frame is not itself a fresh cursor movement.
        assert_eq!(p.cursor(), None);
        assert_eq!(p.take(), None);
        p.moved(41., 26., 640, 480);
        p.capture(Some(2), p.cursor().unwrap());
        assert_eq!(p.take(), Some((2, (41, 26))));
        assert_eq!(p.take(), None);
    }
    #[test]
    fn outside_or_nonfinite_movement_cancels_pending_press() {
        for (x, y) in [
            (-1., 0.),
            (640., 0.),
            (0., 480.),
            (f64::NAN, 0.),
            (0., f64::INFINITY),
        ] {
            let mut p = Pointer::default();
            p.moved(10., 10., 640, 480);
            p.capture(Some(1u8), p.cursor().unwrap());
            p.moved(x, y, 640, 480);
            assert_eq!(p.cursor(), None);
            p.moved(10., 10., 640, 480);
            assert_eq!(p.take(), None);
        }
    }
    #[test]
    fn movement_inside_preserves_original_stamp_and_press_position() {
        let mut p = Pointer::default();
        p.moved(10.9, 12.9, 640, 480);
        p.capture(Some(1u8), p.cursor().unwrap());
        p.moved(20., 30., 640, 480);
        assert_eq!(p.cursor(), Some((20, 30)));
        assert_eq!(p.take(), Some((1, (10, 12))));
        p.capture(None, (20, 30));
        assert_eq!(p.take(), None);
    }
}
