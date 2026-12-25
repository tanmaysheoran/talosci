use std::ops::AddAssign;

pub(super) type Vec3 = [f64; 3];

pub(super) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn normalized(v: Vec3) -> Option<(Vec3, f64)> {
    let length = dot(v, v).sqrt();
    (length > 0.0 && length.is_finite()).then(|| (v.map(|x| x / length), length))
}

pub(super) fn face_normal(corners: [Vec3; 3]) -> Vec3 {
    cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Quadric {
    diagonal: Vec3,
    mixed: Vec3,
    linear: Vec3,
    constant: f64,
    area: f64,
}

impl Quadric {
    pub(super) fn add_face(&mut self, normal: Vec3, point: Vec3, area: f64) {
        self.add_plane(normal, point, area);
        self.area += area;
    }

    pub(super) fn add_plane(&mut self, n: Vec3, point: Vec3, weight: f64) {
        let d = -dot(n, point);
        for axis in 0..3 {
            self.diagonal[axis] += weight * n[axis] * n[axis];
            self.linear[axis] += weight * n[axis] * d;
        }
        self.mixed[0] += weight * n[0] * n[1];
        self.mixed[1] += weight * n[0] * n[2];
        self.mixed[2] += weight * n[1] * n[2];
        self.constant += weight * d * d;
    }

    pub(super) fn mean_error(&self, other: &Self, p: Vec3) -> f64 {
        let area = self.area + other.area;
        if area > 0.0 {
            (self.evaluate(p) + other.evaluate(p)).max(0.0) / area
        } else {
            0.0
        }
    }

    fn evaluate(&self, p: Vec3) -> f64 {
        let squares = [p[0] * p[0], p[1] * p[1], p[2] * p[2]];
        let products = [p[0] * p[1], p[0] * p[2], p[1] * p[2]];
        dot(self.diagonal, squares)
            + 2.0 * (dot(self.mixed, products) + dot(self.linear, p))
            + self.constant
    }
}

impl AddAssign for Quadric {
    fn add_assign(&mut self, other: Self) {
        for axis in 0..3 {
            self.diagonal[axis] += other.diagonal[axis];
            self.mixed[axis] += other.mixed[axis];
            self.linear[axis] += other.linear[axis];
        }
        self.constant += other.constant;
        self.area += other.area;
    }
}
