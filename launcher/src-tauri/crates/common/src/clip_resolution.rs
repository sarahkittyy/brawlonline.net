//! The heights a clip can be rendered at (Settings > Clips).

use serde_json::Value;

/// A rendered video's height (Settings > Clips): 16:9, 720 by default.
pub const CLIP_RESOLUTIONS: [u32; 4] = [480, 720, 1080, 1440];
pub type ClipResolution = u32;
pub const DEFAULT_CLIP_RESOLUTION: ClipResolution = 720;

/// A setting's value as one of them (another value: the default).
pub fn clip_resolution(value: &Value) -> ClipResolution {
    // `includes` compares as SameValueZero: only a number equal to one of them (1080, 1080.0, 1.08e3).
    match value.as_f64() {
        Some(n) => CLIP_RESOLUTIONS.iter().copied().find(|r| f64::from(*r) == n).unwrap_or(DEFAULT_CLIP_RESOLUTION),
        None => DEFAULT_CLIP_RESOLUTION,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_setting_is_one_of_the_heights_or_the_default() {
        for r in CLIP_RESOLUTIONS {
            assert_eq!(clip_resolution(&json!(r)), r);
        }
        assert_eq!(clip_resolution(&json!(1080.0)), 1080);
        for other in [json!(721), json!("1080"), json!(null), json!(true), json!([1080]), json!(1080.5), json!(-480)] {
            assert_eq!(clip_resolution(&other), 720, "{other}");
        }
    }
}
