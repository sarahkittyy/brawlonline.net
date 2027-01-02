//! Places and turns in space: three rows of four numbers.

pub type Vec3 = [f32; 3];

pub fn minus(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}
pub fn unit(a: Vec3) -> Vec3 {
    let l = length(a);
    if l > 1e-9 { a.map(|v| v / l) } else { [0.0, 1.0, 0.0] }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat(pub [[f32; 4]; 3]);

impl Mat {

    pub fn rows(v: [f32; 12]) -> Mat {
        Mat(std::array::from_fn(|r| std::array::from_fn(|c| v[4 * r + c])))
    }
    /// Scaled, turned about x, then y, then z (radians), then moved.
    pub fn placed(turn: Vec3, scale: Vec3, at: Vec3) -> Mat {
        let ([sx, sy, sz], [cx, cy, cz]) = (turn.map(f32::sin), turn.map(f32::cos));
        let t = [[cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz], [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz], [-sy, sx * cy, cx * cy]];
        Mat(std::array::from_fn(|r| [t[r][0] * scale[0], t[r][1] * scale[1], t[r][2] * scale[2], at[r]]))
    }
    /// Turned and scaled by `m`, and `from` comes to `to`.
    pub fn about(m: [Vec3; 3], from: Vec3, to: Vec3) -> Mat {
        Mat(std::array::from_fn(|r| [m[r][0], m[r][1], m[r][2], to[r] - dot(m[r], from)]))
    }
    pub fn at(&self) -> Vec3 {
        [self.0[0][3], self.0[1][3], self.0[2][3]]
    }
    pub fn turn(&self, v: Vec3) -> Vec3 {
        std::array::from_fn(|r| self.0[r][0] * v[0] + self.0[r][1] * v[1] + self.0[r][2] * v[2])
    }
    pub fn point(&self, v: Vec3) -> Vec3 {
        let t = self.turn(v);
        std::array::from_fn(|r| t[r] + self.0[r][3])
    }
    pub fn times(&self, o: &Mat) -> Mat {
        Mat(std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| self.0[r][k] * o.0[k][c]).sum::<f32>() + if c == 3 { self.0[r][3] } else { 0.0 })))
    }
    pub fn inverse(&self) -> Option<Mat> {
        let m = &self.0;
        let row = |r: usize| [m[r][0], m[r][1], m[r][2]];
        let (a, b, c) = (row(0), row(1), row(2));
        let (x, y, z) = (cross(b, c), cross(c, a), cross(a, b));
        let size = dot(a, x);
        if !size.is_finite() || size.abs() < 1e-12 {
            return None;
        }
        let t: [Vec3; 3] = std::array::from_fn(|r| [x[r] / size, y[r] / size, z[r] / size]);
        Some(Mat::about(t, self.at(), [0.0; 3]))
    }
    /// How a surface's direction turns with it: unlike its points', where it is squeezed.
    pub fn normal(&self, v: Vec3) -> Vec3 {
        let m = &self.0;
        let row = |r: usize| [m[r][0], m[r][1], m[r][2]];
        let (a, b, c) = (row(0), row(1), row(2));
        unit([dot(cross(b, c), v), dot(cross(c, a), v), dot(cross(a, b), v)])
    }
    pub fn is_finite(&self) -> bool {
        self.0.iter().flatten().all(|v| v.is_finite())
    }
}
