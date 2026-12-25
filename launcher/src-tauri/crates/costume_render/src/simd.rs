//! Eight pixels worked on at once. Plain arrays: the compiler makes SSE or NEON of the loops.

use std::ops::{Add, AddAssign, BitAnd, Mul, MulAssign, Neg, Sub, Div};

#[derive(Debug, Clone, Copy)]
#[repr(C, align(32))]
pub struct F8(pub [f32; 8]);

/// All bits or none, for each of the eight.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub struct M8(pub [u32; 8]);

/// The smaller, as the processor's own instruction has it (`f32::min` also looks for NaN).
#[inline(always)]
pub fn min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

#[inline(always)]
pub fn max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

#[inline(always)]
pub fn clamp01(a: f32) -> f32 {
    max(0.0, min(1.0, a))
}

#[inline(always)]
pub fn splat(a: f32) -> F8 {
    F8([a; 8])
}

#[inline(always)]
fn zip(a: F8, b: F8, f: impl Fn(f32, f32) -> f32) -> F8 {
    let mut out = [0.0; 8];
    for i in 0..8 {
        out[i] = f(a.0[i], b.0[i]);
    }
    F8(out)
}

#[inline(always)]
fn test(a: F8, b: F8, f: impl Fn(f32, f32) -> bool) -> M8 {
    let mut out = [0; 8];
    for i in 0..8 {
        out[i] = if f(a.0[i], b.0[i]) { u32::MAX } else { 0 };
    }
    M8(out)
}

impl F8 {
    #[inline(always)]
    pub fn max(self, b: F8) -> F8 {
        zip(self, b, max)
    }
    #[inline(always)]
    pub fn min(self, b: F8) -> F8 {
        zip(self, b, min)
    }
    #[inline(always)]
    pub fn sqrt(self) -> F8 {
        let mut out = self.0;
        for v in &mut out {
            *v = v.sqrt();
        }
        F8(out)
    }
    #[inline(always)]
    pub fn abs(self) -> F8 {
        let mut out = self.0;
        for v in &mut out {
            *v = v.abs();
        }
        F8(out)
    }
    /// From 0 to 1.
    #[inline(always)]
    pub fn clamp(self) -> F8 {
        self.max(splat(0.0)).min(splat(1.0))
    }
    #[inline(always)]
    pub fn gt(self, b: F8) -> M8 {
        test(self, b, |a, b| a > b)
    }
    #[inline(always)]
    pub fn ge(self, b: F8) -> M8 {
        test(self, b, |a, b| a >= b)
    }
    #[inline(always)]
    pub fn load(from: &[f32]) -> F8 {
        let mut out = [0.0; 8];
        out.copy_from_slice(&from[..8]);
        F8(out)
    }
}

impl M8 {
    #[inline(always)]
    pub fn select(self, a: F8, b: F8) -> F8 {
        let mut out = [0.0; 8];
        for i in 0..8 {
            out[i] = f32::from_bits((self.0[i] & a.0[i].to_bits()) | (!self.0[i] & b.0[i].to_bits()));
        }
        F8(out)
    }
    /// A bit for each of the eight.
    #[inline(always)]
    pub fn bits(self) -> u32 {
        (0..8).fold(0, |bits, i| bits | (self.0[i] & 1) << i)
    }
}

impl BitAnd for M8 {
    type Output = M8;
    #[inline(always)]
    fn bitand(self, b: M8) -> M8 {
        let mut out = self.0;
        for i in 0..8 {
            out[i] &= b.0[i];
        }
        M8(out)
    }
}

macro_rules! arithmetic {
    ($($op:ident $f:ident $sign:tt)*) => {$(
        impl $op for F8 {
            type Output = F8;
            #[inline(always)]
            fn $f(self, b: F8) -> F8 {
                zip(self, b, |a, b| a $sign b)
            }
        }
        impl $op<f32> for F8 {
            type Output = F8;
            #[inline(always)]
            fn $f(self, b: f32) -> F8 {
                self $sign splat(b)
            }
        }
        impl $op<F8> for f32 {
            type Output = F8;
            #[inline(always)]
            fn $f(self, b: F8) -> F8 {
                splat(self) $sign b
            }
        }
    )*};
}
arithmetic!(Add add + Sub sub - Mul mul * Div div /);

impl Neg for F8 {
    type Output = F8;
    #[inline(always)]
    fn neg(self) -> F8 {
        splat(0.0) - self
    }
}

impl AddAssign for F8 {
    #[inline(always)]
    fn add_assign(&mut self, b: F8) {
        *self = *self + b;
    }
}

impl MulAssign for F8 {
    #[inline(always)]
    fn mul_assign(&mut self, b: F8) {
        *self = *self * b;
    }
}
