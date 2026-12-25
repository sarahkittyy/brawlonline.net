//! Curves looked up instead of worked out for each pixel.

use std::sync::LazyLock;

pub const ROUGHNESS: f32 = 0.553;
pub const SKY_DIRECTIONS: usize = 36;

pub struct Tables {
    /// A byte as it is stored, 0 to 1.
    pub stored: [f32; 256],
    /// A byte's brightness in linear light.
    pub linear: [f32; 256],
    srgb: [f32; 4097],
    pub contrast: [f32; 1025],
    pub grazing: [f32; 1025],
    pub directions: [[f32; 2]; SKY_DIRECTIONS],
}

pub static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let rough = f64::from(ROUGHNESS);
    let smooth = 1.0 - rough;
    Tables {
        stored: std::array::from_fn(|i| i as f32 / 255.0),
        linear: std::array::from_fn(|i| {
            let c = i as f64 / 255.0;
            (if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }) as f32
        }),
        srgb: std::array::from_fn(|i| {
            let c = i as f64 / 4096.0;
            (if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }) as f32
        }),
        contrast: std::array::from_fn(|i| if i == 0 { 0.0 } else { (2.0 * (i as f64 / 1024.0).powf(-0.1)) as f32 }),
        grazing: std::array::from_fn(|i| {
            let c = i as f64 / 1024.0;
            ((smooth * smooth).min((-6.43 * c).exp()) * smooth + 0.0425 - 0.0275 * rough) as f32
        }),
        directions: std::array::from_fn(|i| {
            let angle = i as f64 / 9.0 * std::f64::consts::FRAC_PI_2;
            [angle.cos() as f32, angle.sin() as f32]
        }),
    }
});

impl Tables {
    #[inline(always)]
    pub fn to_linear(&self, c: f32) -> f32 {
        self.linear[((c * 255.0 + 0.5) as usize).min(255)]
    }
    /// Linear light as a screen has it.
    #[inline(always)]
    pub fn srgb(&self, c: f32) -> f32 {
        self.srgb[((c * 4096.0 + 0.5) as usize).min(4096)]
    }
    /// Flat paint skips the lights but not the final brightness.
    pub fn paint(&self, v: f32) -> f32 {
        if v > 0.0 { self.srgb[(((v * 2.0 * v.powf(-0.1)).min(1.0) * 4096.0) as usize).min(4096)] } else { self.srgb[0] }
    }
}
