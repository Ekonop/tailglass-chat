//! Liquid-Glass visual language and widgets for `eframe` / `egui`.

pub mod theme;
pub mod tokens;
pub mod widgets;

#[cfg(feature = "blur")]
pub mod blur;

#[cfg(feature = "blur")]
pub use blur::blur_available;

/// Returns `true` when the optional `blur` `wgpu` shader backend is enabled.
#[cfg(not(feature = "blur"))]
pub fn blur_available() -> bool {
    false
}
