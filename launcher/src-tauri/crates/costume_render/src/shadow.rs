//! Lights with a width: each is many small ones, with a shadow map of its own.

use crate::mesh::{Mesh, Triangle};
use crate::pose::{Light, Pose};
use crate::simd::{max, min, splat, F8};
use crate::vec3::{Vec3, Vec3x8};

/// The small lights asked first: a pixel they agree on is not on a shadow's edge.
pub const PROBES: usize = 6;
const FAR: f32 = -1e9;

pub struct ShadowMap {
    x: Vec3,
    y: Vec3,
    to: Vec3,
    scale: f32,
    offset: [f32; 2],
    size: usize,
    depth: Vec<f32>,
}

pub struct AreaLight {
    pub to: Vec<Vec3>,
    pub probes: [usize; PROBES],
    /// Of each of `to`; empty: it casts no shadows.
    pub maps: Vec<ShadowMap>,
}

impl ShadowMap {
    fn draw(mesh: &Mesh, triangles: &[Triangle], to: Vec3, size: usize) -> ShadowMap {
        let x = to.sideways();
        let y = to.cross(x);
        let mut u: Vec<f32> = mesh.positions.iter().map(|p| p.dot(x)).collect();
        let mut v: Vec<f32> = mesh.positions.iter().map(|p| p.dot(y)).collect();
        let d: Vec<f32> = mesh.flat.iter().map(|p| p.dot(to)).collect();
        let (mut low, mut high) = ([1e9f32; 2], [-1e9f32; 2]);
        for &i in triangles.iter().flatten() {
            for (k, at) in [u[i as usize], v[i as usize]].into_iter().enumerate() {
                low[k] = min(low[k], at);
                high[k] = max(high[k], at);
            }
        }
        let scale = (size - 4) as f32 / max(high[0] - low[0], high[1] - low[1]);
        let offset = low.map(|l| 2.0 - l * scale);
        u.iter_mut().for_each(|u| *u = *u * scale + offset[0]);
        v.iter_mut().for_each(|v| *v = *v * scale + offset[1]);
        // (Eight at a time: the last row's may go past its end.)
        let mut depth = vec![FAR; size * size + 8];
        for t in triangles {
            let [a, b, c] = t.map(|i| i as usize);
            draw_triangle(&mut depth, size, [u[a], v[a], d[a]], [u[b], v[b], d[b]], [u[c], v[c], d[c]]);
        }
        ShadowMap { x, y, to, scale, offset, size, depth }
    }

    /// One where the light reaches and zero in shadow, of the eight points `lanes` has.
    #[inline(always)]
    pub fn look_up(&self, at: Vec3x8, bias: F8, lanes: u32) -> F8 {
        let u = at.dot1(self.x) * self.scale + self.offset[0];
        let v = at.dot1(self.y) * self.scale + self.offset[1];
        let d = at.dot1(self.to) + bias;
        let mut out = splat(1.0);
        let last = self.size as i32 - 1;
        for k in (0..8).filter(|k| lanes >> k & 1 == 1) {
            let (x, y) = (u.0[k] as i32, v.0[k] as i32);
            if x < 0 || y < 0 || x >= last || y >= last {
                continue;
            }
            let (fx, fy, z) = (u.0[k] - x as f32, v.0[k] - y as f32, d.0[k]);
            let from = y as usize * self.size + x as usize;
            let lit = |i: usize| if z >= self.depth[i] { 1.0 } else { 0.0 };
            out.0[k] = lit(from) * (1.0 - fx) * (1.0 - fy)
                + lit(from + 1) * fx * (1.0 - fy)
                + lit(from + self.size) * (1.0 - fx) * fy
                + lit(from + self.size + 1) * fx * fy;
        }
        out
    }
}

/// Keeps what is nearest the light of a triangle: its corners in the map, and how near they are.
#[inline]
fn draw_triangle(depth: &mut [f32], size: usize, p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) {
    const RAMP: F8 = F8([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    let [x0, y0, z0] = p0;
    let [x1, y1, z1] = [0, 1, 2].map(|k| p1[k] - p0[k]);
    let [x2, y2, z2] = [0, 1, 2].map(|k| p2[k] - p0[k]);
    let area = x1 * y2 - x2 * y1;
    if area.abs() < 1e-9 || area.is_nan() {
        return;
    }
    let last = size as i32 - 1;
    let from_x = ((x0 + min(0.0, min(x1, x2))) as i32).max(0);
    let to_x = ((x0 + max(0.0, max(x1, x2))) as i32).saturating_add(1).min(last);
    let from_y = ((y0 + min(0.0, min(y1, y2))) as i32).max(0);
    let to_y = ((y0 + max(0.0, max(y1, y2))) as i32).saturating_add(1).min(last);

    // The weights of the second and third corner, and how they change with each pixel.
    let inverse = 1.0 / area;
    let (fx, fy) = (from_x as f32 - x0, from_y as f32 - y0);
    let (b_dx, b_dy, c_dx, c_dy) = (y2 * inverse, -x2 * inverse, -y1 * inverse, x1 * inverse);
    let (z_dx, z_dy) = (b_dx * z1 + c_dx * z2, b_dy * z1 + c_dy * z2);
    let mut b_row = fx * b_dx + fy * b_dy;
    let mut c_row = fx * c_dx + fy * c_dy;
    let mut z_row = z0 + fx * z_dx + fy * z_dy;
    for y in from_y..=to_y {
        let (mut b, mut c, mut z) = (b_row + b_dx * RAMP, c_row + c_dx * RAMP, z_row + z_dx * RAMP);
        for x in (from_x..=to_x).step_by(8) {
            let at = y as usize * size + x as usize;
            let row = &mut depth[at..at + 8];
            let old = F8::load(row);
            let inside = b.min(c).min(1.0 - b - c).ge(splat(0.0));
            row.copy_from_slice(&inside.select(old.max(z), old).0);
            b = b + b_dx * 8.0;
            c = c + c_dx * 8.0;
            z = z + z_dx * 8.0;
        }
        b_row += b_dy;
        c_row += c_dy;
        z_row += z_dy;
    }
}

impl AreaLight {
    fn new(light: &Light, mesh: &Mesh, triangles: &[Triangle], map_size: usize) -> AreaLight {
        let broad = light.angle > 0.3;
        let x = light.to.sideways();
        let y = light.to.cross(x);
        let count = match (light.casts_shadow, broad) {
            (false, _) => 4,
            (true, true) => 24,
            (true, false) => 16,
        };
        let to: Vec<Vec3> = (0..count)
            .map(|k| {
                let r = f64::from(light.angle / 2.0).tan() * ((k as f64 + 0.5) / count as f64).sqrt();
                let angle = k as f64 * 2.399963;
                (light.to + x * (r * angle.cos()) as f32 + y * (r * angle.sin()) as f32).unit()
            })
            .collect();
        // (Blender spreads shadow edges of small lights wider than the light itself.)
        let map = |to: &Vec3| {
            let off_centre = *to * (1.0 / to.dot(light.to)) - light.to;
            ShadowMap::draw(mesh, triangles, (light.to + off_centre * if broad { 1.0 } else { 2.0 }).unit(), map_size)
        };
        let maps = if light.casts_shadow { to.iter().map(map).collect() } else { Vec::new() };
        AreaLight { to, probes: std::array::from_fn(|k| if k == 0 { 0 } else { count - k.min(count) }), maps }
    }

    pub fn of_pose(pose: &Pose, mesh: &Mesh, casters: &[Triangle], map_size: usize) -> Vec<AreaLight> {
        pose.lights.iter().map(|l| AreaLight::new(l, mesh, casters, map_size)).collect()
    }
}
