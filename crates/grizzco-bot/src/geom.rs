//! Small vector helpers: world points are `[x, y, z]`, y up; ground points `[x, z]`.

/// Ground-plane distance between two world points
pub fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, z) = (a[0] - b[0], a[2] - b[2]);
    (x * x + z * z).sqrt()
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
