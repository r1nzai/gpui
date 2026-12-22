// Modified from Zed's GPUI by r1nzai: see CHANGES.md.
use std::f32::consts::PI;

/// The linear easing function, or delta itself
pub fn linear(delta: f32) -> f32 {
    delta
}

/// CSS's `cubic-bezier(x1, y1, x2, y2)`: the curve from (0, 0) to (1, 1) through those
/// control points, read as progress `y` at time `x`.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 + Copy {
    // Each axis as a polynomial a·t³ + b·t² + c·t.
    let coefficients = |p1: f32, p2: f32| {
        let c = 3.0 * p1;
        let b = 3.0 * (p2 - p1) - c;
        (1.0 - c - b, b, c)
    };
    let (ax, bx, cx) = coefficients(x1, x2);
    let (ay, by, cy) = coefficients(y1, y2);
    let x_at = move |t: f32| ((ax * t + bx) * t + cx) * t;
    move |delta| {
        if delta <= 0.0 || delta >= 1.0 {
            return delta.clamp(0.0, 1.0);
        }
        // Newton's method, then bisection where the slope is too flat for it.
        let mut t = delta;
        let mut solved = false;
        for _ in 0..8 {
            let error = x_at(t) - delta;
            if error.abs() < 1e-6 {
                solved = true;
                break;
            }
            let slope = (3.0 * ax * t + 2.0 * bx) * t + cx;
            if slope.abs() < 1e-6 {
                break;
            }
            t -= error / slope;
        }
        if !solved {
            let (mut low, mut high) = (0.0, 1.0);
            t = delta;
            for _ in 0..32 {
                let x = x_at(t);
                if (x - delta).abs() < 1e-6 {
                    break;
                }
                if x < delta {
                    low = t;
                } else {
                    high = t;
                }
                t = (low + high) / 2.0;
            }
        }
        ((ay * t + by) * t + cy) * t
    }
}

/// The quadratic easing function, delta * delta
pub fn quadratic(delta: f32) -> f32 {
    delta * delta
}

/// The quadratic ease-in-out function, which starts and ends slowly but speeds up in the middle
pub fn ease_in_out(delta: f32) -> f32 {
    if delta < 0.5 {
        2.0 * delta * delta
    } else {
        let x = -2.0 * delta + 2.0;
        1.0 - x * x / 2.0
    }
}

/// The Quint ease-out function, which starts quickly and decelerates to a stop
pub fn ease_out_quint() -> impl Fn(f32) -> f32 {
    move |delta| 1.0 - (1.0 - delta).powi(5)
}

/// A heartbeat: a strong beat, a weaker one, then a rest. Starts and ends at 0 and peaks at 1.
pub fn heartbeat(delta: f32) -> f32 {
    let beat = |center: f32, width: f32, height: f32| {
        let x = (delta - center) / width;
        height * (-x * x).exp()
    };
    beat(0.2, 0.06, 1.0) + beat(0.4, 0.05, 0.58)
}

/// Apply the given easing function, first in the forward direction and then in the reverse direction
pub fn bounce(easing: impl Fn(f32) -> f32) -> impl Fn(f32) -> f32 {
    move |delta| {
        if delta < 0.5 {
            easing(delta * 2.0)
        } else {
            easing((1.0 - delta) * 2.0)
        }
    }
}

/// A custom easing function for pulsating alpha that slows down as it approaches 0.1
pub fn pulsating_between(min: f32, max: f32) -> impl Fn(f32) -> f32 {
    let range = max - min;

    move |delta| {
        // Use a combination of sine and cubic functions for a more natural breathing rhythm
        let t = (delta * 2.0 * PI).sin();
        let breath = (t * t * t + t) / 2.0;

        // Map the breath to our desired alpha range
        let normalized_alpha = (breath + 1.0) / 2.0;

        min + (normalized_alpha * range)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cubic_bezier_matches_css() {
        let ease = super::cubic_bezier(0.25, 0.1, 0.25, 1.0);
        // Chrome's value for CSS's `ease` halfway.
        assert!((ease(0.5) - 0.8024).abs() < 1e-3);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        let linear = super::cubic_bezier(0.0, 0.0, 1.0, 1.0);
        assert!((linear(0.3) - 0.3).abs() < 1e-4);
        let overshoot = super::cubic_bezier(0.24, 1.34, 0.38, 1.0);
        assert!((1..100).any(|i| overshoot(i as f32 / 100.0) > 1.0));
    }
}
