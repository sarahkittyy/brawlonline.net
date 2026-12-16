//! The page's zoom sizes (the `interfaceZoom` setting).

/// The `interfaceZoom` setting's sizes, in percent, as Chrome's zoom steps (80 % to 200 %).
pub const INTERFACE_ZOOM_LEVELS: [u32; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

pub const DEFAULT_INTERFACE_ZOOM: u32 = 100;
