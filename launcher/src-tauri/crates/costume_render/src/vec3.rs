//! Points and directions, one at a time and eight at once.

use crate::simd::{splat, F8};
use std::ops::{Add, Mul, Sub};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Three rows of four, the move in the last column.
pub type Matrix = [f32; 12];

#[inline(always)]
pub fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Add for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn add(self, b: Vec3) -> Vec3 {
        vec3(self.x + b.x, self.y + b.y, self.z + b.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn sub(self, b: Vec3) -> Vec3 {
        vec3(self.x - b.x, self.y - b.y, self.z - b.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn mul(self, s: f32) -> Vec3 {
        vec3(self.x * s, self.y * s, self.z * s)
    }
}

impl From<[f32; 3]> for Vec3 {
    fn from([x, y, z]: [f32; 3]) -> Vec3 {
        vec3(x, y, z)
    }
}

impl Vec3 {
    #[inline(always)]
    pub fn dot(self, b: Vec3) -> f32 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }
    #[inline(always)]
    pub fn cross(self, b: Vec3) -> Vec3 {
        vec3(self.y * b.z - self.z * b.y, self.z * b.x - self.x * b.z, self.x * b.y - self.y * b.x)
    }
    #[inline(always)]
    pub fn unit(self) -> Vec3 {
        let length = self.dot(self).sqrt();
        if length > 1e-12 { self * (1.0 / length) } else { vec3(0.0, 0.0, 1.0) }
    }
    /// Any direction square to this one.
    pub fn sideways(self) -> Vec3 {
        let other = if self.z.abs() < 0.9 { vec3(0.0, 0.0, 1.0) } else { vec3(1.0, 0.0, 0.0) };
        other.cross(self).unit()
    }
}

/// A direction turned by a matrix.
#[inline(always)]
pub fn turn(m: &Matrix, v: Vec3) -> Vec3 {
    vec3(m[0] * v.x + m[1] * v.y + m[2] * v.z, m[4] * v.x + m[5] * v.y + m[6] * v.z, m[8] * v.x + m[9] * v.y + m[10] * v.z)
}

#[inline(always)]
pub fn transform(m: &Matrix, v: Vec3) -> Vec3 {
    turn(m, v) + vec3(m[3], m[7], m[11])
}

#[derive(Clone, Copy)]
pub struct Vec3x8 {
    pub x: F8,
    pub y: F8,
    pub z: F8,
}

impl Vec3x8 {
    #[inline(always)]
    pub fn spread(v: Vec3) -> Vec3x8 {
        Vec3x8 { x: splat(v.x), y: splat(v.y), z: splat(v.z) }
    }
    #[inline(always)]
    pub fn dot(self, b: Vec3x8) -> F8 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }
    /// With one direction for all eight.
    #[inline(always)]
    pub fn dot1(self, b: Vec3) -> F8 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }
    #[inline(always)]
    pub fn unit(self) -> Vec3x8 {
        let s = 1.0 / self.dot(self).sqrt();
        Vec3x8 { x: self.x * s, y: self.y * s, z: self.z * s }
    }
    #[inline(always)]
    pub fn set(&mut self, lane: usize, v: Vec3) {
        self.x.0[lane] = v.x;
        self.y.0[lane] = v.y;
        self.z.0[lane] = v.z;
    }
}
