//! Cubic-bezier easing, the same idea as the web `bezier-easing` library:
//! two control points (x1, y1) and (x2, y2) shape a curve from (0, 0) to
//! (1, 1). Used by the theme cross-fade in the interactive window.

/// Evaluate the cubic bezier with control points (0,0), (x1,y1), (x2,y2),
/// (1,1) at x = `t` (clamped to 0..1) and return y. `x1` and `x2` must be in
/// 0..1 for the curve to be a function of x.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return t;
    }
    let x = |u: f32| ((1.0 - 3.0 * x2 + 3.0 * x1) * u + (3.0 * x2 - 6.0 * x1)) * u * u + 3.0 * x1 * u;
    let y = |u: f32| ((1.0 - 3.0 * y2 + 3.0 * y1) * u + (3.0 * y2 - 6.0 * y1)) * u * u + 3.0 * y1 * u;
    let dx = |u: f32| (3.0 * (1.0 - 3.0 * x2 + 3.0 * x1) * u + 2.0 * (3.0 * x2 - 6.0 * x1)) * u + 3.0 * x1;
    // Newton steps from u = t, then bisection if Newton leaves the interval.
    let mut u = t;
    for _ in 0..8 {
        let err = x(u) - t;
        if err.abs() < 1e-6 {
            return y(u);
        }
        let d = dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        let next = u - err / d;
        if !(0.0..=1.0).contains(&next) {
            break;
        }
        u = next;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if x(mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    y((lo + hi) * 0.5)
}

/// "Fast out, soft settle" curve for the theme cross-fade: like CSS
/// `cubic-bezier(0.22, 1, 0.36, 1)`.
pub fn ease_out_settle(t: f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_and_linear_curve() {
        assert_eq!(cubic_bezier(0.22, 1.0, 0.36, 1.0, 0.0), 0.0);
        assert_eq!(cubic_bezier(0.22, 1.0, 0.36, 1.0, 1.0), 1.0);
        assert_eq!(cubic_bezier(0.22, 1.0, 0.36, 1.0, -1.0), 0.0);
        assert_eq!(cubic_bezier(0.22, 1.0, 0.36, 1.0, 2.0), 1.0);
        // A straight line: (0,0), (0,0), (1,1), (1,1).
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            assert!((cubic_bezier(0.0, 0.0, 1.0, 1.0, t) - t).abs() < 1e-4, "t = {t}");
        }
    }

    #[test]
    fn settle_curve_starts_fast_and_stays_in_range() {
        let mut prev = 0.0f32;
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let v = ease_out_settle(t);
            assert!((0.0..=1.0).contains(&v), "t = {t}, v = {v}");
            assert!(v >= prev - 1e-5, "monotonic at t = {t}: {v} < {prev}");
            prev = v;
        }
        // More than half of the way at a quarter of the time.
        assert!(ease_out_settle(0.25) > 0.6, "{}", ease_out_settle(0.25));
        assert!(ease_out_settle(0.5) > 0.85, "{}", ease_out_settle(0.5));
    }
}
