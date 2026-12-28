//! Small vector helpers: world points are `[x, y, z]`, y up; ground points `[x, z]`.

/// Ground-plane distance between two world points
pub fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, z) = (a[0] - b[0], a[2] - b[2]);
    (x * x + z * z).sqrt()
}

/// `x.hypot(y)` without the call into the C library: for finite numbers glibc's `hypotf` is the
/// square root of the squares' sum in doubles, rounded once to a float, and so is this, to the bit;
/// the rest, infinities and NaNs, by the library's own
pub trait Hyp {
    fn hyp(self, other: f32) -> f32;
}

impl Hyp for f32 {
    #[inline]
    fn hyp(self, other: f32) -> f32 {
        if self.is_finite() && other.is_finite() {
            let (x, y) = (f64::from(self), f64::from(other));
            (x * x + y * y).sqrt() as f32
        } else {
            self.hypot(other)
        }
    }
}

/// Full distance between two world points
pub fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (x * x + y * y + z * z).sqrt()
}

/// `a + t * v`
pub fn along(a: [f32; 3], v: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + v[0] * t, a[1] + v[1] * t, a[2] + v[2] * t]
}

/// The point `u` of the way from one to another
pub fn between(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}

/// The unit vector of a world vector, itself when too short to have one
pub fn unit3(v: [f32; 3]) -> [f32; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n > 1e-9 {
        [v[0] / n, v[1] / n, v[2] / n]
    } else {
        v
    }
}

/// The unit vector of `(x, z)`, zero for a zero vector
pub fn unit2(v: [f32; 2]) -> [f32; 2] {
    let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if n > 1e-6 {
        [v[0] / n, v[1] / n]
    } else {
        [0.0, 0.0]
    }
}

/// The ground-plane unit vector from `a` to `b`
pub fn toward(a: [f32; 3], b: [f32; 3]) -> [f32; 2] {
    unit2([b[0] - a[0], b[2] - a[2]])
}

/// Every coordinate is a number
pub fn finite(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

/// How far along the ground-plane segment from `a` to `b` (0 at `a`, 1 at `b`) it first comes within `r` of `c`, at `from` or later:
/// none when it never does from there
pub fn first_within(a: [f32; 3], b: [f32; 3], c: [f32; 3], r: f32, from: f32) -> Option<f32> {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let (ox, oz) = (a[0] - c[0], a[2] - c[2]);
    let qa = dx * dx + dz * dz;
    let qb = 2.0 * (ox * dx + oz * dz);
    let qc = ox * ox + oz * oz - r * r;
    let at = |s: f32| qa * s * s + qb * s + qc <= 0.0;
    if at(from) {
        return Some(from);
    }
    if qa < 1e-9 {
        return None;
    }
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let s = (-qb - disc.sqrt()) / (2.0 * qa);
    (from..=1.0).contains(&s).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`Hyp::hyp`] is the library's `hypot` to the bit: random floats of every size, both signs, zeros, the smallest and the largest
    #[test]
    fn hyp_is_the_librarys_hypot_to_the_bit() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let same = |x: f32, y: f32| {
            let (a, b) = (x.hyp(y), x.hypot(y));
            assert!(
                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
                "{x:e} {y:e}: {a:e} against {b:e}"
            );
        };
        for _ in 0..4_000_000 {
            let r = next();
            // Any bits at all, and numbers of the sizes a stage has
            let (x, y) = (f32::from_bits(r as u32), f32::from_bits((r >> 32) as u32));
            same(x, y);
            let (u, v) = (
                (r as u32 >> 8) as f32 / 65536.0 - 128.0,
                ((r >> 40) as u32) as f32 / 65536.0 - 128.0,
            );
            same(u, v);
            same(u * 1e-3, v);
        }
        let edges = [
            0.0,
            -0.0,
            f32::MIN_POSITIVE,
            1e-45,
            f32::MAX,
            -f32::MAX,
            1.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for x in edges {
            for y in edges {
                same(x, y);
            }
        }
    }

    #[test]
    fn a_segment_comes_within_a_circle_where_it_crosses_it() {
        let (a, b) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        let c = [6.0, 5.0, 0.0];
        let s = first_within(a, b, c, 1.0, 0.0).unwrap();
        assert!((s - 0.5).abs() < 1e-5, "{s}");
        // Already inside at its start, or at the given fraction, it is there at once
        assert_eq!(first_within(a, b, [0.5, 0.0, 0.0], 1.0, 0.0), Some(0.0));
        assert_eq!(first_within(a, b, c, 1.0, 0.7), Some(0.7));
        // Past it, or never near it, it is not
        assert_eq!(first_within(a, b, [-3.0, 0.0, 0.0], 1.0, 0.0), None);
        assert_eq!(first_within(a, b, [5.0, 0.0, 3.0], 1.0, 0.0), None);
        // A segment that stops short of the circle never reaches it
        assert_eq!(first_within(a, b, [12.0, 0.0, 0.0], 1.0, 0.0), None);
        // Standing still, only where it stands
        assert_eq!(first_within(a, a, c, 1.0, 0.0), None);
    }
}
