//! Where the windows go on the screen.

/// Gap between the corner of the screen and the window.
pub const MARGIN: f32 = 16.0;

/// The top-left corner that puts a window of `size` against the top right of
/// `area`, which is `[left, top, right, bottom]`, leaving `margin`. A window
/// larger than the area keeps to its left and top edges.
pub fn top_right(area: [f32; 4], size: [f32; 2], margin: f32) -> [f32; 2] {
    let [left, top, right, _] = area;
    [(right - size[0] - margin).max(left), top + margin]
}

/// The top-left corner that centres a window of `size` in `area`, which is
/// `[left, top, right, bottom]`. A window larger than the area keeps to its
/// left and top edges.
pub fn centred(area: [f32; 4], size: [f32; 2]) -> [f32; 2] {
    let [left, top, right, bottom] = area;
    [
        (left + (right - left - size[0]) / 2.0).max(left),
        (top + (bottom - top - size[1]) / 2.0).max(top),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [f32; 4] = [0.0, 0.0, 1920.0, 1040.0];
    const WINDOW: [f32; 2] = [380.0, 540.0];

    #[test]
    fn top_right_leaves_the_margin() {
        assert_eq!(top_right(AREA, WINDOW, 16.0), [1524.0, 16.0]);
    }

    #[test]
    fn top_right_follows_the_area_origin() {
        // A monitor to the left of and above the primary one.
        let area = [-1280.0, -200.0, 0.0, 800.0];

        assert_eq!(
            top_right(area, WINDOW, 16.0),
            [-1280.0 + 1280.0 - 380.0 - 16.0, -184.0]
        );
    }

    #[test]
    fn top_right_never_leaves_the_area_when_the_window_is_larger() {
        let small = [100.0, 50.0, 400.0, 300.0];

        assert_eq!(top_right(small, WINDOW, 16.0), [100.0, 66.0]);
    }

    #[test]
    fn centred_puts_the_window_in_the_middle() {
        assert_eq!(centred(AREA, [400.0, 240.0]), [760.0, 400.0]);
    }

    #[test]
    fn centred_follows_the_area_origin() {
        let area = [-1280.0, -200.0, 0.0, 800.0];

        assert_eq!(centred(area, [400.0, 240.0]), [-840.0, 180.0]);
    }

    #[test]
    fn centred_never_leaves_the_area_when_the_window_is_larger() {
        let small = [100.0, 50.0, 400.0, 200.0];

        assert_eq!(centred(small, [400.0, 240.0]), [100.0, 50.0]);
    }
}
