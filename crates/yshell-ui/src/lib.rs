//! Shared appearance-token definitions (mode, accent presets, resolved colors)
//! used by the Host settings/projection and the GPUI UI.

pub mod appearance;

pub use appearance::{
    preset, resolve_accent, AccentColors, AccentPreset, RgbColor, ThemeMode, ACCENT_PRESETS,
    DEFAULT_ACCENT_ID,
};
